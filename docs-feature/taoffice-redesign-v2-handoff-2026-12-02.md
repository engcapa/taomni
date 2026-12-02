# TaOffice v2 开发交接 · 2026-12-02

从当前分支 `feat/taoffice-document-modules` 接手。产品检查点和已推送的分支位置均为 `7a1d80ec7`。远程 `main` 的 `57c0e3089` 已合入，合并提交为 `8b5e1f7aa` 和 `3420e5636`。后续逐项按设计 §6.1 的 TASK-01 至 TASK-15 和 §8 的 AC-01 至 AC-18 开发与验收。 [TaOffice 设计](taoffice-redesign-v2.md) · [计算器设计](tools-calculator-design.md)

集成后的 Word、Excel、PDF 共 120 项单测通过。`pnpm check:refactor`、QA 目录门禁和 Linux、Windows 选集规划通过。签名 Native 与完整 `crash-regression` 仍需在集成后的源码上复跑。

## 已交付及待集成

| 模块 | 当前代码和实测 | 接手动作 |
| --- | --- | --- |
| Word | 当前分支包含 `5ff652b4f`、`d88a699d1` 和 `24a89cb8b`，模块 0.6.7。相同纸型的连续节共页，纸张方向按节修改，奇偶页分节按实际页序插入空白页。旧 DOC 表格选区替换已修复。奇偶页专项 47 项单测、Browser 118/139 和生产构建通过。WPS 重开实际导出件仍为六页，WPS PDF 的第 2、5 页为空白，DOCX 分节和页眉页脚部件保留。 | 签名 Native 140 已静态验证。集成后运行 114/119/140。继续核对阅读溢出分页、页码重启、交替页眉页脚和实际打印。 |
| Excel | 当前分支包含 `465f8bcf5` 和 `7a1d80ec7`，模块及 Rust 宿主为 0.4.15。点选、拖选、跨表、F4 和跨已加载行列的方向键选取已实现，Shift 扩选保留起点。专项 47 项单测、Browser 137/143 和生产构建通过。WPS 重开实际 XLSX，L32 显示 `=COUNTA(M32:M35)` 和结果 1。 | 签名 Native 144 已静态验证，需在集成候选上执行。已加载区间内的指针拖选沿用原交互，跨区间已验证的是键盘路径。 |
| PPT | `4cdbafcec` 交付幻灯片浏览和备注页，同一文件对照 WPS，8 项 Browser 和 52 项单测通过，签名 Native 078 已验证页序、备注写入和重开。Home 字体的粗体、斜体和选区写回保存在 `handoff/taoffice-ppt-font-2026-12-02` 的 `d4064f375`，版本 0.3.19。 | 在 WIP 分支先拆分 TC-141/142 中超过 QA 表达式长度限制的断言，重跑 PPT 单测和生产构建，再执行 Browser、签名 Native 和 WPS 重开。已有生产构建通过，上一轮完整单测在两处修正前有 2 项失败。专项通过后集成，并继续对照打印与功能区。 |
| PDF | `190ca746c` 交付缩略图、大纲、独立查找和键盘缩放。当前分支的 `fb0e79fdc` 将页内填写扩展到 Home 和已渲染的相邻页，模块与宿主版本 0.3.13。该改动 26 项单测、生产构建及 Browser 007/017/099 通过，独立读回得到两页的三项表单修改。 | `fe6f4c20a` 的 Native 018 通过，更新后的 Home 和跨页用例 018 需用 0.3.13 签名包执行。先复现 Native 080 的涂黑后页码与表单控件问题。 |
| Project | 已实现 XLSX 导出、可编辑任务和依赖、按有效工作日历重算及甘特更新，并可导回任务、日历、资源、分配和基线。WPS 12.1.2.29183 将工期 8 改为 16 小时后，后继开始从 12 月 3 日移到 12 月 4 日，甘特条跟随，保存件导回得到同一排程。Calc 26.2.7.3 还验证了起止日期、改前置、例外日历和输出读回。 | 用真实 Microsoft Excel 重做 AC-13 的四类编辑并导回。Calc 24.2.7.2 在编辑后无法重算当前 LET 公式。MPP 只有导出入口，需在已激活的 Windows Microsoft Project 上写出并重开。上次 COM 启动为 `0x80080005`。 |
| Visio | 0.4.0 使用独立签名的 diagrams.net 经典编辑器。VSD/VSDX 可导出可编辑的 draw.io，图纸按原 `.drawio` 路径保存，另存默认也是 `.drawio`，显式选择 VSDX 时才转换。签名 Native 121/123 在 `fe6f4c20a` 通过。 | 用保留的 VSD 和 VSDX 导出件在 diagrams.net Desktop 实际改形状、标签和连接线后保存，独立核对页、样式、分组和端点。补 Microsoft Visio 重开当前生成的 VSDX，核对母版、EMF 与连接器。早期回执见设计 §8.4。 |
| 工作区及其它 | Tao Notepad 有独立大视图，TaOffice 抽屉的六项分别打开独立工作区。Tools 内有 Image、Video、Calculator。Image 的 Core 常规预览与插件编辑各有入口。Explorer 新建通过独立插件生成目标格式。归档兼容、旧格式、模块状态及关闭保护纳入对应设计任务。 | 当前候选补测导航和「打开方式」、Explorer 128/129、Image 126/127、Video、Calculator 001 至 006、归档和真实旧版及带宏样本。旧版和带宏文档保持原件保护，宏禁用。 |

## 本机回执与复跑顺序

以下路径在当前工作站。每份 `summary.json` 含用例摘要，`runner_receipt.json` 记录同一回执的产物摘要。Git 提交、源码摘要和 QA 二进制摘要以对应回执为准。

1. **先复跑签名专项。** `fe6f4c20a` 的 Native 专项为 12 通过、3 失败。080 第 72 步未读到页内字段值。独立解析实际重写文件确认 `ReviewContact=Confirmed reviewer` 位于第 2 页。失败截图显示滚动到了第 2 页附近，页码和缩略图仍选第 1 页。先追踪页码、短末页和连续滚动状态，再核对表单定位与恢复备份。114 本轮第 19 步等待预览超时，旧轮到达第 52 步时格式读回断言失败。119 本轮第 46 步在重开并进入编辑后找不到预期的连续节段落，旧轮通过。先独立复现，再决定改产品或用例。090、106、078、PPT Picture Align 和 Slide Show 已在本轮通过。回执位置见下表。
2. **用同一候选跑受影响用例和完整回归。** `fe6f4c20a` 的本机 Browser 专项 10/10 通过，整批分片 1 为 62/72。多数失败发生在应用启动或重载，还有 Excel 查找对话框焦点超时。减少并发、确认 Vite 热缓存与目标依赖后，先复跑失败项。128、133 和原始失败日志在分片内。旧 `b815603a4` Native 分片 1 至 7 已有回执，共 112 通过、8 失败、1 项缺 SSH/SFTP 跳过。分片 8 和 `fe6f4c20a` Browser 后续分片随交接停止。旧轮 Explorer 010 的回收站撤销及 129 创建流程超时仍需和当前树对照。
3. **本机通过后统一调度 GitHub。** 用已登录的 `gh`，外网代理为 `http://10.1.0.80:3228`。手动调度 `qa-ui-auto-platforms.yml`，显式传候选 `head`、`scope=selected`、`platforms=linux,windows`、`modes=browser,native`、`native_release=true`，同时包含受影响标签、`ui-contract` 和 `crash-regression`。取得 run ID 即运行 `ci_live_monitor.py --run-id <id> --destination <new-dir>`，分片完成就下载和检查。上次自动 PR 运行的选集是合并 SHA `994c27b75`。Native 在下载签名 PDF 或 Media 包时失败，分片无用例结果。Browser 的旧 DOC TC-053 已在本机修复验证。 [上一轮 GitHub 运行](https://github.com/engcapa/taomni/actions/runs/46762195744) · [工作流手册](../qa-ui-auto-tests/ci/README.md)
4. **落实发布验收。** 收齐当前源码的 Microsoft 365 原应用语料、AC-11 三个保存与继续编辑工作流、V-05 延迟和包体数据、四个目标平台的签名包、macOS 验证以及 V-06 G1 至 G11 的原始回执。继续对照本机 WPS。Word、Excel、PPT、PDF 同时以仓库高保真原型和 UI-STANDARD 为准。完成前逐条更新设计 §6.1 和 §8 的实施与验证记录。 [发布验收](taoffice-redesign-v2.md#83-发布边界)

## 证据索引与环境

| 证据 | 当前工作站的位置 |
| --- | --- |
| 本机 QA 工作目录 | `/tmp/taoffice-main-merge.3sWYMo`。集成检查点的静态和单测日志为 `handoff-audit.log`、`handoff-excel-refactor.log`、`handoff-integrated-unit.log`，选集为 `handoff-qa-plan.json`。 |
| 冻结的 `fe6f4c20a` Native 专项 | 工作目录下 `batch-native-focused/run-20261202-082039-217084235/`。回执 `receipt-run-20261202-082039-217084235`，QA release 二进制 SHA-256 为 `ac7fed237043d4c74c85658d1febac3079c69e4b1ffccc84b1c137a1bde58e53`。包摘要在 `signed-batch/*/provenance.json`。 |
| 冻结的 `fe6f4c20a` Browser | 工作目录下 `batch-browser-focused/run-20261202-081629-595994119/`、`batch-linux-browser-shard-1/run-20261202-082300-458806340/` 与 `batch-browser-selection.json`。 |
| 旧版 Native 与 GitHub 分片 | 工作目录下 `fidelity-native-linux-native-shard-*/`、`fidelity-native-selection.json`、`github-46762195744/live-shards/` 与 `qa-live-46762195744.log`。 |
| Word 与 Excel WPS 对照 | `/tmp/taoffice-word-parity.ZE0pxK/` 的 `section-parity-wps-reference.pdf`、`wps-roundtrip-open.png` 和两个 Browser 回执。 `/tmp/taoffice-excel-viewport.M5dbE2/` 的 `wps-export-l32.png`、`xlsx-viewport-readback.json` 和 Browser 回执。 |
| PPT WIP | 本机分支 `handoff/taoffice-ppt-font-2026-12-02` 及 `qa-ui-auto-report/taoffice-handoff-2026-12-02/0001-ppt-font-wip.patch`。与主仓库同父目录的 `.taoffice-ppt-format.seFSgw/` 有分离工作区和 `plugin-build-final.log`、`unit.log`、`browser-focused.log`、`wps/`。 |
| PDF、Project 与 Visio 文件读回 | `/tmp/taoffice-pdf-prototype.5jY33l/readback/` 有涂黑后 PDF 与独立读回。 `/tmp/project-xlsx-readback.LCx1H3/project-xlsx-ac13.json` 有 Calc 证据。QA 工作目录下 `project-wps-workbook/` 有 WPS 排程截图和读回，`visio-diagrams-net/` 有 Browser 实际导出件及 SHA-256。 |

本机按当前操作系统运行。Native 用 `com.taomni.app.qa` 的独立数据、配置和缓存。X11 环境用 Xvfb、独立 `DISPLAY` 和 `dbus-run-session`。本机缺 SSH/SFTP 服务或账户时记录跳过。先跑单测、`pnpm check:refactor` 及用例目录门禁。Browser 使用 CI 的 Playwright 1.55 与 Chromium 140，独立 Vite 缓存和真实依赖目录可避开共享软链的资源解析问题。

新候选须重新构建匹配源码的 QA release 和签名模块。现有 `run-batch-native.sh`、`stage-batch-packages.sh` 与 `stage-batch-remaining.sh` 固定旧 SHA，可借用其隔离、构建和签名流程。Video 宿主构建设置与签名库一致的 `FFMPEG_DIR`。开始构建和下载前检查剩余空间，保留回执、失败现场和可读回文件，及时回收重复下载与临时 profile。
