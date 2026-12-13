# Linux WebKitGTK 前端崩溃（RegExpTestInline SIGSEGV）与长运行前端开销修复设计

## 1. 设计摘要与范围

- **问题类型**：渲染进程崩溃（上游 WebKit 引擎竞态缺陷）+ 长运行内存/磁盘/GC 放大缺陷 + Release 可观测性缺口
- **文档位置**：`docs-issue/linux-webkit-regexp-crash-and-frontend-churn-design.md`
- **设计状态**：可实施（DEC-01/02/03 均已确认，按 P0 → P1 → P2 顺序实施并分阶段提交验证）
- **来源**：本机运行中 Taomni 实例现场排查（2026-12-13）
- **调研基线**：仓库提交 `53e574040`（`2026-12-13`），工作区干净；本机运行已安装正式包 `taomni 0.6.5`（`PID 228068`，Linux Mint 22.3 / Ubuntu 24.04 x86_64，`libwebkit2gtk-4.1-0` / `libjavascriptcoregtk-4.1-0` `2.52.6-0ubuntu0.24.04.2`）
- **平台与运行方式**：Windows、macOS、Linux 三端 Tauri 桌面应用，代码必须兼容三端构建与运行。
- **本轮真机执行端**：本轮仅完成设计落盘与现场只读取证，未改动产品代码，全部自动化与真机验证项为“待执行”；后续落地时本轮优先在 Linux 真机完成复测，Windows 与 macOS 保留完整计划并在 CI / 对应设备补齐。
- **推荐方案**：
  - **P0（直接止血）**：在 Linux 启动入口 [src-tauri/src/main.rs](../src-tauri/src/main.rs)（紧邻 `JSC_useOMGJIT=false`）默认设置 `JSC_maximumRegExpTestInlineCodesize=0`，精准禁用 WebKitGTK 2.52.6 存在竞态空指针解引用的 `DFG::RegExpTestInline` 内联优化，同时保留 JS DFG/FTL JIT、Wasm Baseline 与 Yarr RegExp JIT。
  - **P1（压降触发诱因与长运行开销，三端收益）**：消除多 Notepad 标签 3× 重复定时备份与全库重渲染；消除 `taomni.viewer.drafts.v1` 与 `taomni.taoAlerts.history.v1` 的 `localStorage` 写放大（压降 `26.5 MiB` WAL 膨胀）；对无未保存脏状态的后台 Craft 文档实现空闲/LRU 沙盒回收，暂保留 `screenshot::prewarm`（DEC-02 已定）。
  - **P2（补齐三端可观测性与崩溃恢复）**：为 Release 构建补充有界脱敏的前端错误落盘与 `webview-recovery.log` 运行态指标摘要，为 `AppCrash` 增加带 60s 冷却的“重新加载界面”与“复制详情”操作并补齐 `UI-STANDARD` 映射（DEC-03 已定），同时清理 Linux 在线升级重启时的非 `CLOEXEC` FD 继承。

本次设计覆盖“前端崩溃止血、长运行内存与磁盘写放大治理、三端诊断可观测性补齐”及 Windows/macOS 跨平台影响分析；不改造第三方系统 WebKit 二进制，不更改现有业务文档格式、备份目录协议与插件签名契约。设计完成不代表已实施或已验证。

---

## 2. 当前实现、现场证据与根因分析

### 2.1 实例状态与事件时间线（已证实事实）

对本机运行进程、`coredumpctl`、`journalctl`、`~/.local/share/com.taomni.app/` 做了纯只读取证，时间线如下：

| 时间（CST） | 实例 / 版本 / PID | 事实与证据来源 |
|---|---|---|
| `2026-12-08` 06:46 / 12:07 / 12:13 | 旧版（`0.6.4` 之前）`WebKitWebProcess` `4064974` / `480995` / `487755` | 3 次 `SIGILL`，栈为 `pas_panic_on_out_of_memory_error` ← `JSC::B3::prepareForGeneration`（GridCraft Wasm OMG JIT 崩溃）。已由 `bd256ff4f`（`JSC_useOMGJIT=false`）修复，见 [taoffice-craft-open-latency-design.md](taoffice-craft-open-latency-design.md)。 |
| `2026-12-09 14:12:34` | `v0.6.4`（宿主 `PID 1539088`） | `~/.local/share/com.taomni.app/logs/webview-recovery.log` L50 记录窗口注册，此后连续运行约 **57.5 小时**。 |
| `2026-12-11 23:40:17` | `v0.6.4` 渲染进程 `PID 1539128`（`WebKitWebProcess 4 33`） | 发生 **`SIGSEGV`**（`SEGV_MAPERR`，`si_addr = 0x0000000000000050`），生成 `567.9 MiB` 压缩 coredump（未压缩 `PT_LOAD = 8.83 GiB`）。存储于 `/var/lib/systemd/coredump/core.WebKitWebProces.1000.ada970adc31440a69f6b25604c6f4ce4.1539128.1797003617000000.zst`。 |
| `2026-12-11 23:42:14` | `v0.6.4`（宿主 `PID 1539088`） | coredump 落盘完成后，原生钩子触发并写入 `webview-recovery.log` L51：`event=terminated reason=crashed`。 |
| `2026-12-11 23:55:05 ~ 23:55:21` | `v0.6.4` → 新实例 `PID 4015067` | 用户点击“重试界面”进入 `limited-ui`（L52–L53），随后重启应用（L54）。 |
| `2026-12-12 09:33:41 ~ 09:33:47` | `PID 4015067` → 在线升级为 `v0.6.5`（`PID 228068`） | `polkitd` 记录 `pkexec` 提权安装，新实例 `PID 228068` 启动；L55 记录 `version=0.6.5 event=registered reason=native-hook`。 |
| `2026-12-12 09:33:47 ~ 2026-12-13 09:15` | 当前运行实例 `v0.6.5`（`PID 228068`） | 主 `WebKitWebProcess`（`228128`，编号 `4`）、截图预热 `WebKitWebProcess`（`228151`，编号 `6`）、`WebKitNetworkProcess`（`228107`，编号 `1`）、邮件插件（`228490`）均未重启；`12-12 ~ 12-13` 无 `WebKitWebProcess` coredump，也无新增 `terminated` 记录。 |

> **关键说明**：
> 1. `2026-12-11 23:40:17` 的 `SIGSEGV` 与 `12-08` 的 `SIGILL` 是**完全不同的第二个引擎崩溃**；当前运行的 `v0.6.5` 仅包含 `JSC_useOMGJIT=false`，**仍完整暴露于该 `SIGSEGV` 风险下**。
> 2. 若 `12-12` 期间页面内发生过未导致 `WebKitWebProcess` 退出的 JS/React 级崩溃（`RootErrorBoundary` / `PluginRenderBoundary` / 未捕获 Promise 拒绝），因 Release 构建未启用前端错误落盘且 `fd 1/2` 指向 `/dev/null`，磁盘上不会留下痕迹。

### 2.2 代码与运行态问题定位表

| 位置与符号 | 当前行为 / 契约 | 本次影响 | 依据与确定性 |
|---|---|---|---|
| [src-tauri/src/main.rs](../src-tauri/src/main.rs) `main()` (L40–L47) | Linux 仅默认设置 `JSC_useOMGJIT=false`，未限制 `RegExpTestInline` | 新增 `JSC_maximumRegExpTestInlineCodesize=0` 规避 WebKit Bug #323583 | 源码 + coredump 1539128 + `libjavascriptcoregtk` 反汇编（**已验证**） |
| [src/components/notepad/NotepadEditor.tsx](../src/components/notepad/NotepadEditor.tsx) (L56, L89–L151) | 每个挂载的 `NotepadEditor` 实例各建一个 `NotepadBackupManager`，其 30s 定时任务遍历 `useDocumentStore` 的**全部**脏文本；组件订阅整颗 `useNotepadStore()` | 当前实例 3 个 Notepad 标签每 30s 并发写 6 份重复备份（间隔 ~120ms/230ms）并触发 12 次 `patchDoc` 与全量重渲染 | 源码 + `~/.local/share/com.taomni.app/notepad/backups/` 现场时间戳（**已验证**） |
| [src/lib/notepad/persistence/backupManager.ts](../src/lib/notepad/persistence/backupManager.ts) `flushSnapshot` / `startPeriodicBackup` | 只要 `snapshot.dirty` 为真即无条件写盘，不做内容哈希去重 | 即使文档长时间未编辑仍每 30s 持续写盘 | 源码 + 实测文件尺寸/内容完全一致（**已验证**） |
| [src/stores/viewerDrafts.ts](../src/stores/viewerDrafts.ts) `writeViewerDrafts` & [src/lib/openFile/useViewerRecovery.ts](../src/lib/openFile/useViewerRecovery.ts) (L94–L109) | `useWorkspacePlatformStore.subscribe(schedule)` 在任意工作区变动时触发 `flushDrafts()`；`writeViewerDrafts()` 无条件刷新 `updatedAt: Date.now()` 并写入 `localStorage` | `taomni.viewer.drafts.v1` 在 `26.5 MiB` `localstorage-wal` 中高频出现（426 次），未编辑 Notepad 时仍持续刷新 `updatedAt` | 源码 + WAL 只读扫描 + `updatedAt` 实测（**已验证**） |
| [src/stores/taoAlertStore.ts](../src/stores/taoAlertStore.ts) `upsertHistory` / `pushMailNew` & [ribbon.tsx](../src/components/chat/drawer/ribbon.tsx) L62–L64 & [alerts.ts](../src/components/chat/drawer/alerts.ts) L35–L37 | `pushMailNew` 每次同步用新 `fireAt` 生成新 `historyId` 塞满 300 条（`264 KiB`）；`upsertHistory` 无条件刷新 `lastSeenAt = nowSecs()` 击穿 `sameHistory()`；两处组件重复触发 `recordAlertHistory` | `taomni.taoAlerts.history.v1` 占 `localStorage` 总数据近 50%，WAL 中出现 442 次，频繁全量序列化 264 KiB JSON | 源码 + `localstorage` 副本解析 + WAL 扫描（**已验证**） |
| [src/components/documentworkspace/DocumentWorkspacesView.tsx](../src/components/documentworkspace/DocumentWorkspacesView.tsx) & [ViewerShell.tsx](../src/components/viewer/ViewerShell.tsx) L58–L62 | 通过 `OnFirstVisit` 访问后的 Word/Excel/PPT/PDF Craft 沙盒以 `hidden` 常驻同一主 WebView；当前 `taomni.explorer.tabs.v1` 同时打开 4 个 Office + 3 个 Notepad + 5 个 Explorer + 2 个 Markdown | `PID 228128` 不到 24h 峰值 `VmHWM = 1.50 GiB`、当前 `VmRSS = 859 MiB`（私有脏页 `703 MiB`），显著推高内存压力与 `deleteAllCode()` 频率 | 源码 + `/proc/228128/status` & `smaps_rollup` + `localstorage`（**已验证**） |
| [src-tauri/src/lib.rs](../src-tauri/src/lib.rs) L265 & [screenshot/overlay_open.rs](../src-tauri/src/screenshot/overlay_open.rs) L396 & [startup_profile.rs](../src-tauri/src/screenshot/startup_profile.rs) L60–L68 | `reuse_window: true` 默认开启，`screenshot::prewarm` 启动即常驻隐藏截图 WebView | 额外常驻一个 `WebKitWebProcess`（`PID 228151`，`VmRSS = 142 MiB`、私有脏页 `55.7 MiB`） | 源码 + `/proc/228151/smaps_rollup`（**已验证**） |
| [src-tauri/src/lib.rs](../src-tauri/src/lib.rs) L210、[src/main.tsx](../src/main.tsx) L14–L39、[PluginTabPane.tsx](../src/components/plugins/PluginTabPane.tsx) L16–L21、[webview_recovery/mod.rs](../src-tauri/src/webview_recovery/mod.rs) L270–L355 | Release 禁用 `tauri_plugin_log`；React 边界与全局未捕获异常无落盘；`webview-recovery.log` 无内存/标签上下文；Linux 升级拉起残留旧进程 `/proc/4015067/cgroup` FD | 发生前端报错后缺少磁盘证据，必须依赖 500MB+ coredump 排障 | 源码 + `/proc/228068/fd` + `logs/` 检查（**已验证**） |

### 2.3 崩溃因果链与汇编证据

- **预期 / 实际**：长运行桌面会话在系统内存紧张时可平稳释放缓存并继续运行；实际 `v0.6.4` 主渲染进程 `PID 1539128` 触发 `SIGSEGV` 退出并弹出原生恢复对话框。
- **核心因果链（已证实）**：
  1. **宿主机内存压力触发**：本机内存 `40 GiB / 62 GiB` 已用且 `8.0 GiB Swap` 100% 耗尽（`212 KiB` 空闲），叠加 Taomni 多标签/多 Wasm 沙盒常驻，使 WebKitGTK UIProcess 的 `PressureMonitor`（`PID 228068` 中已消耗 `79.8s` CPU）向 `WebKitWebProcess` 派发 `MemoryPressureEvent`。
  2. **主线程执行 `deleteAllCode()`**：coredump `1539128` 主线程调用栈证实正在执行：
     `WebKit::WebProcess::didReceiveMemoryPressureEvent` (`+0x1030d97`) → `WebCore::MemoryPressureHandler::releaseMemory` (`+0x302da09`) → `WebCore::GarbageCollectionController::deleteAllCode` (`+0x2409565`) → `JSC::VM::deleteAllCode(DeleteAllCodeEffort)` (`+0x14ca370`) → 等待后台 `JITWorklist` 完成。
  3. **并发 `JITWorker` 命中未判空解引用（WebKit Bug #323583）**：
     - 同一时刻后台 `JITWorker`（`tid 2431657`）正在编译一个 DFG 计划。该计划在早先的 `DFGStrengthReductionPhase`（`libjavascriptcoregtk + 0x9f9ace`）检查 `RegExp` 时，`m_state == 1` 且 `inlineCodeSize <= Options::maximumRegExpTestInlineCodesize()`（默认 `500`），于是将 `RegExpTest` 改写为 `DFG::RegExpTestInline`（已从 `.rela.dyn` 步长 16 枚举表与 `0x1b5ddf0` 跳转表确认索引 `228 / 0xe4`）。
     - 随后主线程 `VM::deleteAllCode()` 清空了该 `RegExp` 的编译态（`m_state != 1` / `m_regExpJITCode = nullptr`）。
     - 当 `JITWorker` 进入代码生成 `DFG::SpeculativeJIT::compileRegExpTestInline`（`+0x992a40`）时：
       ```asm
       992a87: cmpb $0x1, 0x18(%rax)   ; regExp->m_state == JITCode ? (已被清空 -> false)
       992a8b: jne  992a93
       992a8d: mov  0x30(%rax), %rax
       992a91: jmp  992a95
       992a93: xor  %eax, %eax         ; rax = NULL
       992a95: mov  0x50(%rax), %rax   ; 未判空直接解引用 -> SIGSEGV (si_addr = 0x50)
       ```
     - 对应上游缺陷为 **WebKit Bug #323583**（`[JSC] RegExpTestInline crashes when deleteAllCode() runs during a DFG/FTL compilation`，上游已于 2026 年 9 月在 `320684@main` / PR #73389 修复；而 Ubuntu 24.04 安装的 WebKitGTK `2.52.6` 发布于 `2026-08-19`，早于该修复）。
- **根因状态**：**已验证**（主线程/工作线程双栈、寄存器 `rax=0`、`si_addr=0x50`、枚举索引 `228 = RegExpTestInline` 与上游 Bug #323583 完全吻合）。

---

## 3. Windows 与 macOS 是否有相同问题（及尚未被用户报告的原因）

将本次发现拆分为 **引擎层崩溃（P0）**、**前端/宿主长运行开销（P1）** 与 **诊断/卫生缺口（P2）** 三层逐端核对：

| 问题类别 | Linux (WebKitGTK 2.52.6) | macOS (`WKWebView` / Apple WebKit) | Windows (`WebView2` / Chromium V8) |
|---|---|---|---|
| **P0：WebKit Bug #323583（`DFG::RegExpTestInline` + `deleteAllCode` SIGSEGV）** | **存在且已复现**（`2.52.6` 发布于修复前） | **条件性存在（高风险区间）**：同为 Apple JavaScriptCore（JSC）引擎；凡运行未包含 `320684@main`（2026-09 修复）的系统 WebKit/Safari 版本的 macOS 均存在同一竞态缺陷；已升级到含该修复的 macOS/Safari 版本则免疫 | **不存在**：Windows 使用 Chromium/V8，不含 JSC / DFG / Yarr / `RegExpTestInline` |
| **P0 同源内存压力引发渲染进程退出** | **存在**（`connect_web_process_terminated` 已接管） | **存在**：`WebContent` 超限会被 Jetsam 终止，已由 [lib.rs](../src-tauri/src/lib.rs) L175–L178 `on_web_content_process_terminate` 接管 | **存在（不同引擎机制）**：单渲染进程持续堆积 Wasm/JS 堆会触碰 V8 堆上限或 Windows Commit Charge 导致 `RENDER_PROCESS_EXITED`，已由 [webview_recovery/mod.rs](../src-tauri/src/webview_recovery/mod.rs) L601 接管 |
| **P1.1：Notepad 多标签 3× 重复定时备份与全量重渲染** | **存在（已实测）** | **100% 相同存在**（纯前端代码） | **100% 相同存在**（纯前端代码；且每次新写 JSON 文件会触发 Windows Defender 实时扫描，额外放大 CPU/IO 开销） |
| **P1.2：`localStorage` 写放大（`taoAlerts.history.v1` + `viewer.drafts.v1`）** | **存在（WAL `26.5 MiB`）** | **100% 相同存在**：`WKWebView` 同样使用 WebKit SQLite WAL `localStorage`，主线程 264 KiB 同步序列化与 WAL 膨胀模式一致 | **写频次与主线程序列化开销 100% 相同**；但 Chromium `localStorage` 底层是 LevelDB 且自动后台压缩，磁盘上不易表现出单个 26 MiB 未 checkpoint 的 WAL 文件 |
| **P1.3：多 Craft Wasm 沙盒同进程保活 + 截图预热常驻** | **存在**（`228128` 峰值 `1.50 GiB` + `228151` `142 MiB`） | **100% 相同存在**（`OnFirstVisit` 保活全部已访问 Office 沙盒 + `startup_profile::DEFAULT.reuse_window = true` 启动常驻隐藏截图 `WebContent` XPC 进程） | **100% 相同存在**（全部 Office 沙盒共享同一主 WebView2 渲染进程 + 隐藏截图预热窗口常驻） |
| **P2.1 & P2.2：Release 前端错误无落盘、`webview-recovery.log` 缺诊断字段** | **存在** | **100% 相同存在**（[lib.rs](../src-tauri/src/lib.rs) L210、`RootErrorBoundary`、`PluginRenderBoundary` 三端共用） | **100% 相同存在** |
| **P2.3：在线升级重启继承 `/proc/<old_pid>/cgroup` 非 `CLOEXEC` FD** | **存在**（Linux `pkexec`/重启链特有） | **不存在**（无 `/proc` cgroup FD，且由 LaunchServices/AppKit 重启） | **不存在**（使用 [windows_update_relaunch.rs](../src-tauri/src/windows_update_relaunch.rs)，Win32 默认不继承句柄） |

### 为什么 Windows 和 macOS 用户尚未报告？

1. **Windows 根本不会触发 P0 的 `SIGSEGV`**：
   - V8 与 JSC 完全不同，不存在 `RegExpTestInline` 与 `deleteAllCode()` 竞态。
   - Windows 上真正存在的 P1（Notepad 重复写盘、`localStorage` 写放大、多 Office Wasm 常驻）表现为**慢性资源消耗与轻微卡顿**，而不是立刻崩溃；且 WebView2 的 LevelDB 会定期后台压缩，掩盖了 `localStorage` 写放大在磁盘尺寸上的直观看感。只有长时间连续挂机并同时打开大量 Office/大文件时，才可能演化为缓慢变卡或偶发渲染进程 OOM。
2. **macOS 虽然共享 JSC 引擎，但命中 Bug #323583 的概率远低于本机 Linux 环境**：
   - **内存压力触发机制差异**：本机 Linux 采用固定 `8 GiB` Swap 分区且已 100% 写满，WebKitGTK 的 `PressureMonitor` 每秒轮询 `/proc/meminfo` 和 `/proc/zoneinfo` 并高频派发 `MemoryPressureEvent` → `deleteAllCode()`；而 macOS 具备内核内存压缩（`vm_compressor`）和 SSD 动态扩展 swap 文件，常规桌面使用下 `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` 触发临界 `deleteAllCode()` 的频次远低得多，因此很难撞上“DFG 后台线程恰好编译到 `RegExpTestInline` 且尚未完成”的毫秒级竞态窗口。
   - **系统更新节奏差异**：Apple 会通过 macOS/Safari 安全更新推送较新的 WebKit 版本；而 Ubuntu 24.04 LTS 的 `webkit2gtk 2.52.6` 固定在 2026-08 节点，滞后于上游 2026-09 的修复。
   - **需要特别注意 macOS 缓解手段差异**：macOS 的 `WKWebView` 通过 `launchd`/XPC 启动沙盒化 `com.apple.WebKit.WebContent`，**宿主进程 `std::env::set_var("JSC_...", ...)` 不会被 XPC 子进程继承**（`__XPC_JSC_*` 在签名/硬化运行时 Release 构建中也受系统策略限制、不可作为生产依赖）。因此在 macOS 上，**针对未修复 WebKit 版本的唯一可靠应用侧缓解，就是通过 P1 降低 `WebContent` 内存占用与分配抖动**，减少触发内核内存压力和 `deleteAllCode()` 的机会，并结合提示保持系统 Safari/WebKit 更新。
3. **重度长运行复合负载 + 缺乏静默上报**：
   - 本机 Linux 是重度开发宿主机（Docker、Keycloak、Vite、Chrome、Rust 编译并发运行，Taomni 连续运行 57.5 小时且挂满 4 类 Office 文档 + 3 个 Notepad + 邮件轮询 + 多终端），属于极端高压放大器。
   - 同时，三端 Release 构建均未持久化 React/JS 级错误日志，即使其他端偶发插件面板异常或瞬时错误，用户随手重试/重启后也不会留下可回溯记录。

---

## 4. 修复验收与保持的行为

| ID | 场景与前置条件 | 用户动作或触发 | 必须观察到的结果 | 适用平台 / 边界 |
|---|---|---|---|---|
| **AC-01** | Linux 桌面启动且外部未设置 `JSC_maximumRegExpTestInlineCodesize` | 启动 Taomni 主进程并创建主 WebView | 进程及子 `WebKitWebProcess` 继承 `JSC_maximumRegExpTestInlineCodesize=0`（与 `JSC_useOMGJIT=false` 并存）；外部已显式设置该变量时不被覆盖；高频 `RegExp.prototype.test()` 热点循环与 Craft 文档均正常工作且不触发 `SIGSEGV` | Linux 原生；Windows/macOS 编译与启动不受影响 |
| **AC-02** | 同窗口挂载 ≥3 个 Notepad 标签，其中 2 个含未保存修改且不再继续编辑 | 保持静止等待 ≥2 个自动备份周期（默认 60s+） | 每个周期内每个脏文档最多落盘 1 次（非 3 次）；内容未发生变化时跳过重复写盘；不引起其他未变更 Notepad 标签无谓重渲染；真正编辑后仍按节流与周期正常落盘且可恢复 | 三端桌面 + 浏览器单测 |
| **AC-03** | 存在未保存 Notepad 草稿与 ≥300 条邮件/提醒记录，切换非 viewer 工作区或多次收到同一邮箱同步 | 切换工作区、标签或触发重复邮件/提醒同步 | 草稿内容未变时 `taomni.viewer.drafts.v1` 不触发 `localStorage.setItem`；同一邮箱重复同步不无限挤占历史条目，提醒实质未变时不因 `lastSeenAt` 重写整份 `taomni.taoAlerts.history.v1`；原有提醒跳转、历史搜索与草稿恢复保持不变 | 三端桌面 + 浏览器单测 |
| **AC-04** | 同时打开多个 Craft Office 文档（Word/Excel/PPT/PDF）并切换回终端/其他工作区静置 | 后台空闲达到阈值或超过活跃上限，随后切回该文档标签 | 无未保存修改的后台 Craft 沙盒按 LRU/空闲策略卸载并释放渲染进程内存；存在未保存修改或活跃中的文档绝不卸载；切回被回收标签时自动复用共享 Wasm 加载器恢复展示；`screenshot::prewarm` 行为保持不变 | 三端桌面 + 浏览器单测 |
| **AC-05** | Release 构建下发生 `RootErrorBoundary` / `PluginRenderBoundary` / `window.onerror` / `unhandledrejection` 或 WebProcess `terminated` | 触发前端渲染异常或模拟渲染进程退出 | 前端错误按有界轮转写入脱敏诊断日志（不含文档内容/凭据/标题），`webview-recovery.log` 附带非敏感运行态摘要（时长、内存档位、标签类型计数）；[AppCrash](../src/components/recovery/AppCrash.tsx) 提供“重新加载界面”（带 60s 冷却与禁用原因说明）与“复制详情”（`Copy → Check` 反馈），保留 `app-crash` / `app-crash-detail` 测试契约并满足 `UI-STANDARD` 规则映射 | 三端桌面 + 浏览器单测 + `ui-contract` |
| **AC-06** | Linux 通过在线更新重启到新版本 | 完成更新并拉起新实例 | 新进程 `/proc/<pid>/fd` 不再继承旧进程的 `/proc/<old_pid>/cgroup` 等非标准 FD | Linux 原生 |

---

## 5. 修复方案与关键决策

### 5.1 逐项对应根因的修复设计

1. **P0（对应 AC-01）**：在 [src-tauri/src/main.rs](../src-tauri/src/main.rs) `#[cfg(target_os = "linux")]` 启动段（创建任何线程与 WebView 之前），抽取可单测的辅助函数（如 `apply_linux_webkit_workarounds()`）并在未设置时写入：
   - 保留 `JSC_useOMGJIT=false`
   - 新增 `JSC_maximumRegExpTestInlineCodesize=0`
   - 依据对本机 `libjavascriptcoregtk-4.1.so.0.10.14` `+0x9f9aef` 的验证：`cmp %eax, 0x918(%rcx); jb skip`，任何编译后字节数 `> 0` 的正则表达式都会跳过 `DFG::RegExpTestInline`，回退至安全路径 `DFG::RegExpTest`（仍走 Yarr JIT）。
2. **P1.1（对应 AC-02）**：
   - 取消 [NotepadEditor.tsx](../src/components/notepad/NotepadEditor.tsx) L134–L151 的每实例全库定时备份，改为单点协调（由根级 hook 或 `NotepadBackupManager` 单例统一驱动 1 个定时器，或按 `docKey` 严格隔离且由 [backupManager.ts](../src/lib/notepad/persistence/backupManager.ts) 维护 `lastFlushedSignature` 对内容/编码/换行去重）。
   - 将 [NotepadEditor.tsx](../src/components/notepad/NotepadEditor.tsx) L56 的 `useNotepadStore()` 替换为按 `docKey` 和具体字段的细粒度 selector。
3. **P1.2（对应 AC-03）**：
   - [viewerDrafts.ts](../src/stores/viewerDrafts.ts)：`writeViewerDrafts()` 先比对现有草稿实质字段（排除 `updatedAt`），若无增删改直接 `return`，不调用 `localStorage.setItem`。
   - [useViewerRecovery.ts](../src/lib/openFile/useViewerRecovery.ts)：移除对整个 `useWorkspacePlatformStore` 的盲订阅，仅在 `file-viewer` 标签集变化或文档脏状态变化时调度 `flush()`。
   - [taoAlertStore.ts](../src/stores/taoAlertStore.ts)：`sameHistory` 与 `upsertHistory` 在提醒实质内容（`id`/`title`/`count`/`fireAt`/`kind`）未变时不因 `lastSeenAt` 触发持久化；对 `mail_new` 历史按 `mailAccountId`（或账号+日期桶）聚合更新而非每次同步追加新项；移除 [ribbon.tsx](../src/components/chat/drawer/ribbon.tsx) 与 [alerts.ts](../src/components/chat/drawer/alerts.ts) 的重复 `recordAlertHistory` effect，收敛到单一调用点（或在 `pushMailNew`/`pushAiDone`/notes alert 更新源头统一入史）。
4. **P1.3（对应 AC-04，待 DEC-02）**：
   - 针对 [DocumentWorkspacesView.tsx](../src/components/documentworkspace/DocumentWorkspacesView.tsx) 的非活跃 Craft 面板，仅对“非当前激活 + 无未保存脏状态 + 超出空闲/数量上限”的标签执行沙盒卸载，切回时自动重新挂载并复用 [craftRuntime.js](../src-tauri/crates/taomni-plugin-api/frontend/craft/craftRuntime.js) 共享 Wasm 缓存。
   - 针对 Linux/三端 `screenshot::prewarm`（[overlay_open.rs](../src-tauri/src/screenshot/overlay_open.rs)），评估是否保留热启动或引入空闲自动销毁（见 DEC-02）。
5. **P2（对应 AC-05、AC-06）**：
   - 新增有界轮转脱敏前端错误命令（`frontend_error_report`，写入 `app_log_dir()/frontend-errors.log`，单文件上限 256 KiB、保留 2 份轮转，强制剥离路径/内容/凭据字段，仅保留时间、版本、阶段、错误名与有限长度脱敏堆栈），接入 `RootErrorBoundary`、`PluginRenderBoundary`、`window.onerror`、`unhandledrejection`。
   - 扩充 [webview_recovery/mod.rs](../src-tauri/src/webview_recovery/mod.rs) `record()`（仅附加非敏感数值字段：`uptime_s`、`tab_kinds` 计数、系统可用内存/Swap 百分比档位、当前进程 RSS MB）。
   - Linux 在线更新重启前关闭非标准 FD（或为新拉起子进程设置 `pre_exec` 清理 `fd >= 3`）。

### 5.2 决策记录

| DEC ID / 问题 | 可行选项、影响与代价 | 结论或待决推荐及理由 | 状态 | 决策来源 | 关联 AC / TASK / V |
|---|---|---|---|---|---|
| **DEC-01** Linux WebKitGTK 2.52.6 `RegExpTestInline` 崩溃规避方式 | A. 设 `JSC_maximumRegExpTestInlineCodesize=0`（精准跳过 `RegExpTestInline`，保留全部 JS DFG/FTL 与 Yarr RegExp JIT）<br>B. 设 `JSC_useRegExpJIT=false`（关闭全部正则 JIT，回退 Yarr 解释器，大文本/终端/语法高亮正则性能下降）<br>C. 设 `JSC_useDFGJIT=false`（关闭 DFG/FTL，全前端明显变慢） | **采用 A**；已在实机 `libjavascriptcoregtk` 汇编层证实 `0x9f9aef` 唯一门控，性能代价近乎为零；后续可按 WebKitGTK 版本门控退役 | 用户已定 | 用户确认启动全部完善开发（2026-12-13） + 汇编验证 | AC-01 / TASK-01 / V-01, V-05 |
| **DEC-02** 后台内存压降范围（Craft 后台卸载 + `screenshot::prewarm` 策略） | A. 仅修 P1.1 + P1.2<br>B. 在 A 基础上为无脏状态的后台 Craft 文档加 LRU/空闲回收，保留 `screenshot::prewarm`<br>C. B + 截图预热按需创建/销毁 | **采用 B**：对无未保存脏状态的后台 Craft 文档做 LRU/空闲沙盒回收，暂保留 `screenshot::prewarm` 热启动体验 | 用户已定 | 用户明确选定 B（2026-12-13：“按你的推荐做 Craft 后台回收、暂保留截图预热”） | AC-04 / TASK-04 / V-04 |
| **DEC-03** `RootErrorBoundary`（`AppCrash`）是否增加“重新加载界面”按钮与 `UI-STANDARD` 映射 | A. 仅补齐脱敏错误落盘，保持现有静态报错页<br>B. 落盘同时在 `AppCrash` 增加“重新加载界面”按钮（60s 冷却、禁用原因可见）、“复制详情”反馈，并补齐 `UI-STANDARD` 映射与规则绑定用例 | **采用 B**：与 `webview-recovery` 60s 冷却策略对齐，满足 `UI-BTN-02/03`、`UI-FBK-03/08`、`UI-FND-01/02/04/07`、`UI-A11Y-01/02/03`、`UI-FOC-01` | 用户已定 | 用户明确选定 B（2026-12-13：“新增，带 60s 冷却并补 UI-STANDARD 映射”） | AC-05 / TASK-05 / V-03, V-06 |

### 5.3 接口与共享契约

| 类型 / 名称 | 调用方 → 实现方 | 输入及序列化 | 输出 / 错误 / 事件 | 兼容规则 |
|---|---|---|---|---|
| `apply_linux_webkit_workarounds()`（拟新增内部函数） | [main.rs](../src-tauri/src/main.rs) `main()`（单线程启动前） | 读取/写入进程环境变量 `JSC_useOMGJIT`、`JSC_maximumRegExpTestInlineCodesize` | 无返回，尊重已存在环境变量 | 仅 `#[cfg(target_os = "linux")]`；不影响 `coreApiVersion` 与模块契约 |
| `frontend_error_report`（拟新增 Tauri 命令） | [main.tsx](../src/main.tsx)、[PluginTabPane.tsx](../src/components/plugins/PluginTabPane.tsx) → `src-tauri/src/commands/` | `{ phase: "startup" \| "ui" \| "plugin" \| "window-error" \| "unhandled-rejection", name: string, message: string, stack?: string, componentStack?: string, pluginSlug?: string }`（前端与后端双重截断与脱敏） | `Result<(), String>`（失败静默吞掉，绝不引发二次崩溃） | 需在 `src/stubs/` 同步补 noop stub，保持浏览器开发模式兼容 |
| `webview-recovery.log` 行格式（现有扩展） | [webview_recovery/mod.rs](../src-tauri/src/webview_recovery/mod.rs) `record()` | 保留现有前缀 `<ts> version=<v> window=<hash> event=<e> reason=<r>`，尾部追加可选键值 `uptime_s=<n> rss_mb=<n> mem_avail_pct=<n> swap_free_pct=<n>` | 仍保持 2 MiB × 2 轮转 | 尾部键值追加，向后兼容现有日志解析与脱敏约定 |

---

## 6. 改动清单

| 路径 / 模块 | 具体变更与保持的约束 | 相关 AC | 所属任务 |
|---|---|---|---|
| `src-tauri/src/main.rs` | Linux 启动前在未设置时设置 `JSC_maximumRegExpTestInlineCodesize=0`，并补单元测试 | AC-01 | TASK-01 |
| `src/components/notepad/NotepadEditor.tsx`、`src/lib/notepad/persistence/backupManager.ts`、（拟新增）单例备份调度入口 | 收敛全局周期备份为单一调度器并按内容签名去重；`NotepadEditor` 改用细粒度 store selector | AC-02 | TASK-02 |
| `src/stores/viewerDrafts.ts`、`src/lib/openFile/useViewerRecovery.ts`、`src/stores/taoAlertStore.ts`、`src/components/chat/drawer/ribbon.tsx`、`src/components/chat/drawer/alerts.ts` | `writeViewerDrafts` 内容 diff 后再落盘；收窄 `useViewerRecovery` 订阅；`taoAlertStore` 邮件历史去重聚合、避免 `lastSeenAt` 击穿判等、移除重复 effect | AC-03 | TASK-03 |
| `src/components/documentworkspace/DocumentWorkspacesView.tsx`、`src-tauri/src/screenshot/overlay_open.rs`（条件性，取决于 DEC-02） | 后台无脏状态 Craft 文档空闲/LRU 回收；按 DEC-02 决定是否调整 `screenshot::prewarm` | AC-04 | TASK-04 |
| `src/main.tsx`、`src/components/plugins/PluginTabPane.tsx`、`src/stubs/`、（拟新增）`src-tauri/src/frontend_diagnostics.rs`、`src-tauri/src/commands/mod.rs`、`src-tauri/src/webview_recovery/mod.rs` | Release 脱敏前端错误落盘 + `webview-recovery.log` 运行态指标；按 DEC-03 决定 `AppCrash` 重载按钮 | AC-05 | TASK-05 |
| Linux 更新重启逻辑（需实施前核对 `updater` / `relaunch` 落点） | 重启前清理非标准 FD，避免继承旧进程 `/proc/<old_pid>/cgroup` | AC-06 | TASK-06 |

---

## 7. 实现任务与交接

### TASK-01 Linux WebKitGTK `RegExpTestInline` 崩溃止血（可直接开始）
- **职责与文件范围**：`src-tauri/src/main.rs`（及对应单测）。
- **依赖**：无阻塞（DEC-01 为非 UI 局部缓解，确认实施范围即可开工）。
- **实施内容**：抽取 Linux 启动环境变量配置函数，保留 `JSC_useOMGJIT=false`，新增 `JSC_maximumRegExpTestInlineCodesize=0`（不覆盖已有值），附清楚注释引用 WebKit Bug #323583 及实机汇编依据。
- **对应验收 / 验证**：AC-01 / V-01、V-05。

### TASK-02 修复 Notepad 多实例重复备份与全量重渲染（可直接开始）
- **职责与文件范围**：`src/components/notepad/NotepadEditor.tsx`、`src/lib/notepad/persistence/backupManager.ts` 及配套单测。
- **依赖**：无。
- **实施内容**：确保无论打开多少个 Notepad 标签，仅存在 1 个全局周期备份定时器（或每文档独立定时且仅备份自身）；为 `NotepadBackupManager` 增加内容/编码/换行签名缓存，内容无变化时跳过 `notepadBackupWrite` 与 `patchDoc`；将 `NotepadEditor` 的 `useNotepadStore()` 拆为按 `docKey` 的细粒度 selector。注意保持文件行数 ≤800（`NotepadEditor.tsx` 当前 797 行，严禁继续膨胀，应将周期备份逻辑抽到独立模块）。
- **对应验收 / 验证**：AC-02 / V-02。

### TASK-03 修复 `localStorage` 写放大（可直接开始）
- **职责与文件范围**：`src/stores/viewerDrafts.ts`、`src/lib/openFile/useViewerRecovery.ts`、`src/stores/taoAlertStore.ts`、`src/components/chat/drawer/ribbon.tsx`、`src/components/chat/drawer/alerts.ts` 及配套单测。
- **依赖**：无。
- **实施内容**：`writeViewerDrafts` 仅在草稿键值或内容/编码/换行实际变化时更新 `updatedAt` 并写入；收窄 `useViewerRecovery` 对 `useWorkspacePlatformStore` 的订阅；`taoAlertStore` 按 `mailAccountId` 聚合 `mail_new` 历史且仅在实质内容变更时持久化，消除 `ribbon.tsx` 与 `alerts.ts` 的重复 `recordAlertHistory` effect。
- **对应验收 / 验证**：AC-03 / V-03。

### TASK-04 后台 Craft 文档内存回收（DEC-02 已定）
- **职责与文件范围**：`src/components/documentworkspace/DocumentWorkspacesView.tsx`、（拟新增）`src/components/documentworkspace/useCraftSandboxEviction.ts` 及配套单测；保留 `src-tauri/src/screenshot/overlay_open.rs` 预热行为不变。
- **依赖**：DEC-02 已确认选 B，可直接开工。
- **实施内容**：在不丢失脏文档编辑态、不破坏 `taoffice` 既有双文档共享 Wasm 契约前提下，对后台闲置（默认 5 分钟）或超出保留上限（默认保留最近 2 个后台无脏 Craft 面板）的无脏状态 Craft 标签卸载其 `ModuleDocumentPane`/iframe，保留标签元数据；切回时自动重新挂载并复用共享 Wasm 加载器。
- **对应验收 / 验证**：AC-04 / V-04。

### TASK-05 补齐 Release 前端崩溃诊断、`AppCrash` 恢复交互与 `webview-recovery.log` 上下文（DEC-03 已定）
- **职责与文件范围**：`src/main.tsx`、（拟新增）`src/components/recovery/AppCrash.tsx`、`src/lib/frontendDiagnostics.ts`、`src/components/plugins/PluginTabPane.tsx`、`src/stubs/`、`src/locales/`、`src-tauri/src/webview_recovery/mod.rs`、拟新增 `src-tauri/src/frontend_diagnostics.rs`、及 `qa-ui-auto-tests/` 规则映射用例与目录。
- **依赖**：DEC-03 已确认选 B，可直接开工。
- **实施内容**：实现有界脱敏 `frontend_error_report` IPC（含 browser stub），接入根边界、插件边界、全局错误/Promise 拒绝；抽取 `AppCrash` 组件复用共享 `Button` 与主题令牌，提供带 60s `sessionStorage` 持久化冷却的“重新加载界面”按钮（冷却期禁用并展示倒计时原因）及“复制详情”反馈；在 `webview_recovery::record` 尾部追加非敏感运行态指标；补齐 `ui_standard` 映射用例并登记 `policy.yaml` / `feature-list.md`。
- **对应验收 / 验证**：AC-05 / V-03、V-06。

### TASK-06 Linux 升级重启 FD 清理与最终集成回归（可直接开始）
- **职责与文件范围**：Linux 更新重启路径 + 全量本地门禁与 GitHub Workflows 回归统筹。
- **依赖**：集成回归依赖 TASK-01 ~ TASK-05 合并完成。
- **实施内容**：排查并修复 Linux 更新拉起时的非 `CLOEXEC` FD 继承；执行本地 `pnpm check:refactor`、`pnpm build`、`pnpm test`、`cargo test --lib`、`cargo fmt --check`，并通过 GitHub Actions 执行受影响用例、`ui-contract`（如改 UI）与完整 `crash-regression`。
- **对应验收 / 验证**：AC-06 / V-05、V-06。

---

## 8. 自动化测试计划

| V ID | AC / 用途 | 层级与文件（拟新增标注） | 前置数据与操作 | 核心断言 | 命令与工作目录 | 改前依据 / 改后结果 |
|---|---|---|---|---|---|---|
| **V-01** | AC-01 / 环境变量默认设置与外部覆盖保护 | Rust unit：`src-tauri/src/main.rs`（拟新增测试） | 在未设置与已设置 `JSC_maximumRegExpTestInlineCodesize` 两种状态下调用辅助函数 | 未设置时写入 `"0"`；外部预设值不被覆盖；`JSC_useOMGJIT` 行为不变 | `src-tauri/` 下执行 `cargo test --bin taomni`（或将辅助函数置于 `lib` 跑 `cargo test --lib`） | 改前无此设置 / 待执行 |
| **V-02** | AC-02 / Notepad 单次定时备份、内容去重与正常编辑恢复 | Vitest：`src/lib/notepad/persistence/backupManager.test.ts`、`src/components/notepad/NotepadEditor.test.tsx`（拟新增/扩充） | 同时挂载 3 个 `NotepadEditor`（2 个脏未命名草稿），fake timers 推进 90s；随后编辑其中一个文档再推进 | 静置 90s 内无重复 `notepadBackupWrite` 调用；编辑后正常写入 1 次；相邻保存/恢复行为保持通过 | 仓库根目录：`pnpm exec vitest run src/lib/notepad/persistence/backupManager.test.ts` | 现场实测 30s 写 6 次 / 待执行 |
| **V-03** | AC-03 & AC-05 / `localStorage` 去重写与错误上报脱敏 | Vitest：`src/stores/viewerDrafts.test.ts`、`src/stores/taoAlertStore.test.ts`、`src/main.test.tsx`（拟新增/扩充） | 连续调用 `writeViewerDrafts` 无内容变化；同一邮箱多次 `pushMailNew` 与跨秒 `recordHistory`；触发 `RootErrorBoundary` | 无变化时不调用 `localStorage.setItem`；邮件历史不按次无限追加且不重写 264 KiB；错误上报调用且不包含敏感正文 | 仓库根目录：`pnpm exec vitest run src/stores/viewerDrafts.test.ts src/stores/taoAlertStore.test.ts` | 现场 WAL 26.5 MiB / 待执行 |
| **V-04** | AC-04 / 后台 Craft 文档回收与脏态保护（条件性） | Vitest + 原生回归（沿用 `TC-TAOFFICE-180` / `TC-TAOFFICE-203` 等） | 依次打开 Word/Excel，切至其他工作区触发空闲回收；另测试带脏编辑文档不被回收 | 无脏文档沙盒释放且切回重新就绪；脏文档保留未保存内容 | Vitest + GitHub QA Workflows | 待 DEC-02 / 待执行 |
| **V-05** | AC-01 & AC-06 / Linux 原生真机复测与 `crash-regression` | 原生真机 + GitHub Workflows（Linux / Windows / macOS） | 启动新构建二进制检查 `/proc/<webprocess>/environ` 与 `/proc/<pid>/fd`；执行 `RegExp.test` 热点 + 内存压力探针 + `crash-regression` | `WebKitWebProcess` 继承 `JSC_maximumRegExpTestInlineCodesize=0`；无 `SIGSEGV`；`webview-recovery.log` 无新增 `terminated`；无残留旧 PID FD | 本地隔离 QA Profile + GitHub Actions `platforms` workflow | Core `1539128` 实锤 SIGSEGV / 待执行 |
| **V-06** | AC-05 / 仓库静态与边界门禁 | 静态检查 + 全量回归 | 执行格式化、重构行数与边界检查、前后端构建 | `pnpm check:refactor`（含 800 行上限与 UI lint）、`pnpm build`、`cargo fmt --check`、`cargo test --lib` 全绿 | 仓库根目录与 `src-tauri/` | 基线待实施后执行 / 待执行 |

---

## 9. 三端真机验证手册

### 环境与准备
- **Linux（当前运行端，本轮实施后必测）**：x86_64，Linux Mint 22.3 / Ubuntu 24.04，`libwebkit2gtk-4.1-0` `2.52.6-0ubuntu0.24.04.2`；使用隔离 `NEWMOB_DATA_DIR` / QA 二进制及本地打包 `.deb` 验证，绝不改动真实 `~/.local/share/com.taomni.app`。
- **macOS（跨平台验证端，后续在 macOS runner / 真机补齐）**：arm64/x86_64，`WKWebView`；通过 GitHub Actions macOS 分片执行受影响用例与 `crash-regression`，手工核验长运行内存占用、`localStorage` 体积与前端错误日志。
- **Windows（跨平台验证端，后续在 Windows runner / 真机补齐）**：x86_64，`Edge WebView2`；PowerShell 使用 `$env:NEWMOB_DATA_DIR = "..."` 启动隔离实例，核验 Notepad 备份目录写入频次、Defender 开启下无 30s 重复风暴、受影响用例与 `crash-regression`。

### Linux 真机检查步骤（待实施后执行）
1. 启动隔离 QA 构建，运行 `tr '\0' '\n' < /proc/<WebKitWebProcess_pid>/environ | grep JSC_`，确认同时存在 `JSC_useOMGJIT=false` 与 `JSC_maximumRegExpTestInlineCodesize=0`。
2. 打开 3 个 Notepad 标签（2 个含未保存文本），静置 2 分钟，检查隔离目录 `notepad/backups/` 新增文件数应为 `0`（编辑后仅新增 1 份）。
3. 打开 Mail/工作区反复切换 20 次并触发邮件同步，检查 `tauri_localhost_0.localstorage-wal` 尺寸维持在合理区间（数百 KiB 级而非数十 MiB）且 `taomni.viewer.drafts.v1` 的 `updatedAt` 未在无编辑时刷新。
4. 在高负载/低内存模拟下打开 Word/Excel/PPT/PDF 并高频操作正则搜索与终端输出，检查 `coredumpctl` 与隔离 `webview-recovery.log` 无 `SIGSEGV` / `terminated`。
5. 验证完成后停止隔离进程并清理临时 `NEWMOB_DATA_DIR`。

---

## 10. 风险、未决项与回退

| 项目 | 影响与依据 | 建议 / 缓解 / 最小验证 | 阻塞的具体任务 | 解除条件 |
|---|---|---|---|---|
| **macOS 旧系统 WebKit 仍无法用 `JSC_*` 环境变量止血** | macOS `WebContent` 由 XPC 隔离，无法依赖宿主 `set_var` 传递 `JSC_maximumRegExpTestInlineCodesize=0` | 依赖 P1 压降内存压力减少 `deleteAllCode()` 触发 + 引导更新 macOS/Safari | 不阻塞 Linux/三端 P0–P2 | 上游 macOS 系统自带 WebKit 更新至含 `320684@main` 的版本 |
| **未来 WebKitGTK 升级后清理 workaround** | 长期保留 `JSC_maximumRegExpTestInlineCodesize=0` 仅损失极小部分 `RegExp.test` 内联微优化，无功能风险 | 后续待发行版 WebKitGTK 包含 `320684@main` 后可按 `webkit_get_major/minor/micro_version` 门控退役 | 不阻塞 | Ubuntu/主流发行版升级 WebKitGTK 版本 |

**回退边界**：P0 为单个 Linux 环境变量默认值（支持通过外部 `JSC_maximumRegExpTestInlineCodesize=500` 即时覆盖回退，无需重编）；P1/P2 不变更现有备份文件与 `localStorage` 键名格式，均可安全回退代码而无数据迁移风险。

**当前可立即开始的任务**：全部任务（`TASK-01` ~ `TASK-06`）已解除决策阻塞，按顺序推进并分阶段 checkpoint 提交。

---

## 11. UI 规范符合性（DEC-03：`AppCrash` 崩溃恢复页）

- **受影响入口**：`src/components/recovery/AppCrash.tsx`（由 `src/main.tsx` 的 `RootErrorBoundary` 与 `renderStartupCrash` 渲染），含独立样式与共享 `Button` 原语。
- **适用规则 ID 与可观察结果**：
  - `UI-FND-01` / `UI-FND-02` / `UI-FND-04`：仅使用 `--taomni-*` 语义令牌（支持浅深主题）及相对字号类（`text-ui-title` / `text-ui-body` / `text-ui-small` / `taomni-mono`），零硬编码色与裸 px。
  - `UI-FND-07`：`[data-testid="app-crash-detail"]` 保持可选中、可复制（`select-text`）。
  - `UI-BTN-02` / `UI-A11Y-01` / `UI-A11Y-02` / `UI-FOC-01`：使用共享 `Button`（原生 `type="button"`、清晰 `:focus-visible` 焦点环、可访问名称支持中英文 i18n）。
  - `UI-BTN-03`：触发重载后 60 秒冷却期内（经 `sessionStorage` 跨重载持久化）“重新加载界面”按钮禁用，同时通过相邻状态说明与 `aria-describedby` 可见告知剩余冷却秒数与原因。
  - `UI-FBK-03` / `UI-FBK-08` / `UI-A11Y-03`：错误信息包含发生内容、原因详情与下一步操作；提供“复制详情”按钮，点击后图标与文案切换并经 `aria-live="polite"` 播报结果，失败时展示可见提示。
- **已登记例外**：无新增例外；桌面 UI lint 基线保持空（`{}`）。

---

## 12. 实施提交与验证证据

### 12.1 里程碑提交记录（分支 `fix/webkit-regexp-crash-and-frontend-churn`，已合入 `main` 并同步至 `ec685a237`）

| 阶段 | Commit SHA | 变更摘要 | 对应任务 |
|---|---|---|---|
| 设计归档 | `ba0ac6ded` | 落盘根因、三端分析、AC/TASK/V 验收设计与 DEC-01/02/03 结论 | 文档基线 |
| 前端减压 | `1ca44cdf3` | `NotepadBackupManager` 快照去重、跨标签单定时器 `sharedBackupCoordinator`、`NotepadEditor` 细粒度订阅；`viewerDrafts` / `useViewerRecovery` / `taoAlertStore` 消除 `localStorage` 写放大与邮件历史膨胀 | TASK-02、TASK-03 |
| Craft 回收 | `305137594` | `CraftSandboxHost`（`src/components/viewer/craftSandboxEviction.ts`）对后台空闲且无未保存草稿的 Craft 文档（Word/Excel/PPT/PDF）按 LRU（最多 2 个）+ 5 分钟空闲回收；保留 `screenshot::prewarm` | TASK-04、DEC-02 |
| Linux P0 & FD | `3f8e97360` | `src-tauri/src/linux_startup.rs` 启动前默认写入 `JSC_maximumRegExpTestInlineCodesize=0`（并存 `JSC_useOMGJIT=false`）并清理自重启继承的 WebKit/Pango/proc FD；`containment_linux.rs` 子进程 `pre_exec` 对 `fd >= 3` 执行 `SYS_close_range(..., CLOSE_RANGE_CLOEXEC)` | TASK-01、TASK-06、DEC-01 |
| 诊断与恢复 UI | `32455acaa` | 新增 `frontend_error_report` 原生命令（`frontend-errors.log` 256 KiB × 2 轮转脱敏）；`webview-recovery.log` 附带无敏感上下文指标（`uptime_s` / `tabs` / `kinds` / Linux `rss_mb` & `mem_avail_pct`）；上线符合 `UI-STANDARD` 的 `AppCrash.tsx`（60s 防循环冷却 + 复制反馈） | TASK-05、DEC-03 |
| UI 规范用例 | `f8dfe5539`、`b2bc6202e`、`3be2e9467` | 新增并校准 `TC-UIC-038-app-crash-recovery`（映射 9 条 `UI-STANDARD` 规则、双主题对比度、键盘复制反馈与跨重载 60s 冷却），同步 `policy.yaml` / `dependencies.yaml` / `feature-list.md` / `testid-catalog.md` | V-05、DEC-03 |
| 同步 `main` | `ec685a237` | 合并远端 `main`（含 PR #968 / #969 / #970），无冲突 fast-forward | 同步基线 |

### 12.2 本地静态与单元测试验证结果

| 验证项 | 命令 | 结果 |
|---|---|---|
| Rust 格式化与单测（P0 & FD & 隔离） | `cargo fmt --check`、`cargo test --lib linux_startup`、`cargo test --lib plugin::host` | `linux_startup` 3/3 通过、`plugin::host` 23/23 通过 |
| Rust 单测（诊断日志 & 恢复） | `cargo test --lib webview_recovery` | 18/18 通过（含 `/proc/meminfo` 解析、Home 路径脱敏、256 KiB × 2 轮转与既有生命周期用例） |
| 合并 `main` 后前端单测 | `pnpm exec vitest run`（16 个受影响与相邻单测文件） | 16 文件 91/91 全部通过（覆盖 `backupManager`、`sharedBackupCoordinator`、`viewerDrafts`、`useViewerRecovery`、`taoAlertStore`、`documentStore`、`NotepadEditor`、`craftSandboxEviction`、`ViewerShell`、`ModuleDocumentPane`、`DocumentWorkspacesView`、`frontendDiagnostics`、`AppCrash`、`RecoveryWorkspace`、`PluginTabPane`、`tabSurface`） |
| TypeScript & 生产前端构建 | `pnpm exec tsc --noEmit`、`pnpm build` | 均通过（0 错误） |
| 合约 / 边界 / 行数 / UI Lint 门禁 | `pnpm check:refactor` | 全通过：911 native commands、274 facade exports、29 literal events、961 modules 无环、6251 文件均 ≤ 800 行、桌面 UI lint 基线保持空（`{}`） |
| QA 用例合约与目录审计 | `dev_contract.py --base main --head HEAD`、`python3 -m qa_ui_auto.audit --gate` | 全通过（1259 cases，0 errors，`catalog: up to date`） |

### 12.3 GitHub Actions 跨平台验证收据

1. **Plugin Host 跨平台隔离门禁（`qa-modular-plugin-host.yml`）**
   - **Run ID**：`49062357360`（source SHA：`f8dfe5539a96afe8d074286462670807545b2641`）
   - **结果**：**5/5 全部通过**（`hello-plugin` ubuntu-24.04 / windows-2022 / macos-15、Windows Defender 隔离执行、macOS Hardened Runtime），确认 `containment_linux.rs` 的 `FD_CLOEXEC` 变更无回归。

2. **三端全量 `crash-regression` + `ui-contract` + 受影响用例（`qa-ui-auto-platforms.yml`）**
   - **Run ID**：`49062307171`（source SHA：`f8dfe5539a96afe8d074286462670807545b2641`，`native_release=true`，覆盖 Linux / Windows / macOS × Browser / Native 共 21 个分片、851 次用例执行，0 基础设施错误）
   - **三端 Release 构建哈希**：
     - `native-build-linux-x64-release`：`59bea1737b5d52f232bb307421937fe07cde54540603733a49ce956acee34cdb`（通过，`native-contracts` 通过）
     - `native-build-windows-x64-release`：`bf6a5ccd9b224d27ae602f18d3047007c18c44ef113b119cc086503d8baad58a`（通过，`native-contracts` 通过）
     - `native-build-macos-arm64-release`：`0808e006d9913e031cfb81a3d14b9e9bfa25a86ae63ffcfc190457e5e2ab4ea3`（通过）
   - **分片汇总**：`linux-browser` 135/141、`linux-native` 124/143（`linux-native-shard-1` 36/36 全绿，receipt `receipt-run-20261213-042724-291075807`）、`windows-browser` 136/141、`windows-native` 124/143、`macos-browser` 135/141、`macos-native` 117/142。
   - **失败隔离证据**：
     - 本分支引入的唯一失败为 `TC-UIC-038-app-crash-recovery` 用例自身脚本问题（已在 `b2bc6202e` 与 `3be2e9467` 修复并于下方 Run `49081687231` 三端全绿通过）。
     - 其余失败项（74 项 `TC-TAOFFICE-*` 已知画布 OCR/焦点问题，另有并行分支处理；`macos-native-shard-4/TC-FILE-OPEN-008` 与 `TC-UIC-035` 与基线 Run `49053669093` 报错完全一致；`linux-native-shard-2/TC-MOBILE-013` 为移动端配对码等待超时，Windows/macOS 原生均通过）均已核对确认与本分支改动无关。

3. **合并 `main` 后精准三端浏览器验收（`qa-ui-auto-platforms.yml`，`exact_cases=true`）**
   - **Run ID**：`49081687231`（source SHA：`ec685a2375f1529ecf5e9fd094a824e22fb9d4d6`，`TC-UIC-038-app-crash-recovery` `case_sha256`：`3f62fcc746e4c6bae6815a510e5792423472881998dd7f171ea1caeb98a7a239`）
   - **结果**：**三端 21/21（7/7 × 3 OS）全部通过（`exit_code: 0`）**：
     - `linux-browser`（`ubuntu-24.04` X64）：7/7 通过，receipt `receipt-run-20261213-075939-808959617`
     - `windows-browser`（`windows-2025` X64）：7/7 通过，receipt `receipt-run-20261213-075937-343542600`
     - `macos-browser`（`macos-15` ARM64）：7/7 通过，receipt `receipt-run-20261213-080031-725024000`
     - 覆盖用例：`TC-UIC-038-app-crash-recovery`、`TC-RECOVERY-005`、`TC-RECOVERY-006`、`TC-RECOVERY-007`、`TC-FILE-OPEN-047`、`TC-NP-109`、`TC-UIC-035-tab-overview-modal`。

### 12.4 仍需后续生产环境跟踪项（显式留痕）
- **Linux WebKitGTK 2.52.6 多日长跑真机观察**：上述 CI 与单测已验证代码正确性、三端原生构建与跨平台回归；生产 `.deb` 升级安装到本机桌面后，仍需在真实多日运行中核对 `/proc/<WebKitWebProcess>/environ` 包含 `JSC_maximumRegExpTestInlineCodesize=0`、`tauri_localhost_0.localstorage-wal` 体积平稳以及不再出现 `SIGSEGV` core dump。
