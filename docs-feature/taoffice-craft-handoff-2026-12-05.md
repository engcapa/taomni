# TaOffice Craft 接手与生产验收清单 · 2026-12-05

## 当前状态

已在 Windows 接续开发。分支为 `feat/taoffice-craft-embed`，完整 native 回归、同源 GitHub 验收和生产发布待完成。

- `7db9ba182` 接入 Craft 编辑器内打开文件的工作区标签、更新 Word/Excel/PPT 的功能区布局，并修复 Word 隐式东亚字形回退。Word 0.6.27、Excel 0.4.44、PPT 0.3.36、PDF 0.3.26 属于这批候选。
- Windows 已用用户提供的 DOCX 副本复现并验证字体修复。旧版 `29b4fb411` 报告 Aptos 缺失，候选版的引擎报告为空，第一页渲染可识别中文。TC-TAOFFICE-181、182 也已通过该候选的字体专项。原件 SHA-256 与输入副本相同。证据保存在本机 `D:/tqa/craft-dec05/baseline`、`local-word-sample` 和 `focus`。隔离 QA 核心使用本地测试签名公钥，候选分支保留发布信任配置。
- Windows 的 175～179 已通过。Word、Excel 与 PPT 已实测两种功能区布局、原路径保存和工作区标签。PDF 同名文件各有工作区标签，切换保留插入的 PDF 页面，两个原件的字节保持一致。回执见本机 `D:/tqa/craft-dec05/focus-tabs`、`focus-remaining`、`ppt-recheck`。这些目录也保留了更早的失败和仍待迁移的场景。
- 180 已通过本机 Windows QA Release。正常退出和重新启动后，欢迎页有零个 Office 画布和零次 Office 资源请求。通过文件浏览器打开 Word 后，协议只提供 Word 的 `index.js`、沙盒 HTML 和 WASM。证据见 `D:/tqa/craft-dec05/startup-native/run-20261205-140721-981221600`，回执 ID 为 `receipt-run-20261205-140721-981221600`。该轮从 `f63736665` 构建，运行使用了 180 的 YAML 引号修正。核心 SHA-256 为 `92a9829150ac38acb153fb25d49e96b3a8bbb75236ad0397eb35c81078ac2c0b`。
- Windows 完整选集已执行 186 项，111 通过、74 失败、1 跳过。175～182 和 Notepad 108～110 均通过。TC-FILE-OPEN-008 跳过，原因是本机未配置 POSIX SSH/SFTP。四组原始回执、案例摘要及失败截图分别位于 `D:/tqa/craft-dec05/windows-native-shard-1/run-20261205-140837-605531700`、`windows-native-shard-2/run-20261205-143838-804592700`、`windows-native-shard-3/run-20261205-151312-445740000` 和 `windows-native-shard-4/run-20261205-154426-949399200`。选集 `D:/tqa/craft-dec05/windows-native-f63736665.json` 的 SHA-256 为 `28d3592c8e7bff9345f9095dd90ba9c0425b56cfb40f2cc54b15deab4cd7396c`。四组运行均使用上述核心，GitHub 验收待 Windows 选集通过。
- 034 和 040 已在 Windows 验证系统另存选择器、重开、PDF 标准批注与页序、PPT 文本及换序，并独立读回保存件。共用的 Craft 宿主保留 DOCX、XLSX、PPTX 原件在成功另存副本后的草稿和关闭保护。单测覆盖取消后重试、写出副本后仍可保存原件。
- Windows 的 129 抓到 Explorer 新建对话框查询完整模块目录后，已打开的隐藏编辑器重载并等待超时。核心已区分目录读取和生命周期撤销。129 在新核心上创建九类文件、核对 PDF 共享画布，并检查返回 Word 后的草稿。178 加入带未保存页切到 Notepad 再返回的操作。
- Excel 兼容阅读使用独立原生宿主。0.4.45 的清单与现有宿主握手版本 0.4.43 不一致。`55c3ee947` 将两者同步到 0.4.46，Windows 的 050 和 110 已在签名包上通过，覆盖 XLS、XLSB、ODS 和 XLSM。
- Windows 隔离 QA Release 候选 `322632fde` 的专项为 10 通过、0 失败、0 跳过。选集为 Notepad 108～110 和 TaOffice 034、040、050、110、112、125、129。回执 `receipt-run-20261205-174905-029997400`、各 case 摘要及包身份位于 `D:/tqa/craft-dec05/focused-322632fde/run-20261205-174905-029997400`。核心 SHA-256 为 `25c5f37c5284705766cb3b2f8304bb7502e7bd1dd27ca85997840f4a52cf9864`。
- 102 在同一个核心和 Word 0.6.28 上通过。该轮加载了迁移后的用例，实测键盘拆段、合并、撤销、原路径保存和重开。读回确认段落顺序、粗体、表格、页眉页脚和分页符。回执 `receipt-run-20261205-175908-919136500` 位于 `D:/tqa/craft-dec05/word-paragraphs-322632fde/run-20261205-175908-919136500`。用例 SHA-256 为 `49471a7ec58a5ced49e0d91d066cf703d9a053aff49590bb9a11b254237635da`。
- `322632fde` 的 Windows 手测回归为 11 通过、0 失败、0 跳过，覆盖 Mobile 013 和 TaOffice 121、164、175～182。回执 `receipt-run-20261205-180058-323487700`、用例摘要及各模块包身份位于 `D:/tqa/craft-dec05/user-regressions-322632fde/run-20261205-180058-323487700`。
- `4ce1c2e48` 按最新手测反馈将 Word、Excel、PPT 的收起按钮移至功能区右端。折叠后，展开按钮位于上一行右端。Windows QA Release 的 175～177 已实点两处控件并核对尺寸。Word 画布高度从 533 增至 627 像素，Excel 网格从 474 增至 566 像素，PPT 画布从 477 增至 569 像素，重新展开后均恢复。175、176 的截图与回执 `receipt-run-20261205-183028-081457700` 位于 `D:/tqa/craft-dec05/right-ribbon-4ce1c2e48/run-20261205-183028-081457700`。该轮 177 首次布局检查通过，重开后点击旧坐标未新增幻灯片。修订坐标后，112、177 在同一构建通过，回执 `receipt-run-20261205-183410-152027800` 位于 `D:/tqa/craft-dec05/right-ribbon-focused-replay/run-20261205-183410-152027800`。两轮核心 SHA-256 为 `67fd6e253b0de45ecbbe0171e18d981947f560a97df87065a67d8663e172d15e`。

- PPT 功能区展开修复在 `666aad2e3`，`fe57411fb` 补了保存重开后二次折叠的验证。PDF 标签与共享编辑器同步修复在 `29b4fb411`。最初的交接 checkpoint 更新 `TC-TAOFFICE-180`，加入退出确认和 Vault 按需解锁。
- 最近的 GitHub 基线为 `ffda56bc7`。Windows 的 Word 和 PPT 中文字体专项通过，三系统冷启动用例停在退出确认，macOS 的 PDF 另存仍停在系统保存面板。最终候选需取得同源回执。[GitHub 基线运行](https://github.com/engcapa/taomni/actions/runs/47465856602)
- 发布前优先跑通冷启动和用户手测专项，随后恢复旧用例的业务覆盖，收齐完整回归、原应用兼容性、性能与 G1～G11 回执。签名资产校验和安装、升级、回退均通过后再完成生产发布。

## 接手入口

- 从 GitHub 分支 `feat/taoffice-craft-embed` 的最新交接提交接手，核对 `git log -5 --oneline --decorate` 与 `git status --short`。[GitHub 分支](https://github.com/engcapa/taomni/tree/feat/taoffice-craft-embed)
- 产品目标是让用户在文件浏览器打开真实文件，沿 WPS、Microsoft 365 的常用路径完成编辑、保存并继续工作。用 v2 的 §6 工作包、§8 全部 AC/V 条目，以及同一真实文件的参照截图验收。旧交接保留了样本和历史行为，新渲染器需要重新验证这些行为。[v2 设计](taoffice-redesign-v2.md) · [原交接](taoffice-redesign-v2-handoff-2026-12-03.txt) · [WPS 参照与截图](taoffice-research/wps-linux-20261203/README.md) · [四份原型评审](taoffice-redesign-v2.6-review.md)
- Word、Excel、PPT、PDF 分别使用 WordCraft、GridCraft、DeckCraft、PdfCraft。当前插件版本依次为 **0.6.29、0.4.47、0.3.38、0.3.26**。模块入口在 `src-tauri/plugins/taoffice-*/renderer/`，共享宿主和沙盒适配在 `src-tauri/crates/taomni-plugin-api/frontend/craft/`。升级时核对源码 revision、发布 ZIP 摘要、配套词库、许可证、补丁和匹配的 WASM/JS，按受影响插件各自递增版本。旧格式转换、Excel 兼容阅读、Vault 和草稿恢复各有独立职责，清理旧 UI 前核对仍在使用的入口。[集成记录](taoffice-research/craft-web-embed-2026-12-04.md) · [源码固定与编译](../scripts/taoffice-craft/compile.py) · [打包](../scripts/taoffice-craft/build.mjs)
- 文件浏览器已有“新建 → TaOffice”模板，见 `f569d5fae`、`9943914c7`。Project、Image 保持原产品范围。Visio 继续使用 diagrams.net，验证范围包括用户点名的编辑和菜单定位。Notepad 使用 Code Workspace 的语法能力。后续设计按“一个独立问题、一个可复现用例、一个可回退的 checkpoint”推进。

## 上生产待办

### 1. 跑通手测问题的专项

- [ ] 用同一候选构建 QA release 核心和四个独立签名模块。确认包版本、源 SHA、平台、摘要和 detached 签名，使用隔离的 QA 配置走商店安装、启用，再从文件浏览器打开原件。
- [ ] 先跑 180。在设置页启用 Vault 按需解锁，安装并启用四个签名模块，确认退出并等待旧进程结束。重启后在欢迎页核对零 Office 编辑器、零签名资源请求，再通过文件浏览器打开 `VariousPictures.docx`，核对只有 Word 资源被加载。若失败，保留 `native-application-restarts.jsonl` 与 `office-startup-*.json`。[冷启动用例](../qa-ui-auto-tests/cases/TC-TAOFFICE-180-cold-first-use-native.testcase.yaml)
- [ ] 在最终候选复跑 175～179、181～182。177 在首次展开和重开后各采集功能区截图与画布几何，并读回新增幻灯片。178 覆盖同名文档、快速切换、取消关闭及取消另存，保留原件和副本读回。181、182 在 Linux、Windows 保留字体截图和实际引擎缺失列表。
- [ ] 运行生命周期 Rust 专项及并发 native 重现，核对保存租约和撤销。跟随系统语言与显式切换分开实测。配对比较启动、字体和 PDF 原始耗时，记录采样条件及 p50/p95。

### 2. 恢复旧版行为覆盖，补齐 WPS 和 Microsoft 365 对照

- [x] 核对前两次 GitHub 运行的 16 个分片摘要 SHA-256。43 个用例至少失败过一次，各分片均报告 0 跳过。已登记失败步骤、预期业务结果和原始截图位置。[历史回执复核](taoffice-research/craft-hosted-regressions-2026-12-05.md)
- [ ] 先迁移 `crash-regression` 中的 034 和 040，分别覆盖 PDF 批注、旋转、页序和 PPT 编辑、另存、原路径保存与重开。将旧选择器换成 Craft 菜单、功能区、画布和系统键鼠操作，保留磁盘读回及未改内容的断言。缺失能力须先实现，再重跑原业务场景。
- [ ] 完成 Windows、macOS 共同失败的 36 项。Word 为 054、071、102、104、112、114、119、140、150。Excel 为 073、090、094、098、106 和 `TC-UIC-DLG-excel-find-native`。PPT 为 040、060、069、076、078、082、084、086、088、096、142，以及 `TC-UIC-DLG-ppt-picture-align-native`、`TC-UIC-DLG-ppt-slide-show-native`。PDF 为 034、074、080、092、100，以及 `TC-UIC-DLG-pdf-protection-native`、`TC-UIC-DLG-pdf-split-native`。跨模块工作区为 125。macOS 的 `TC-EXPLORER-013` 和 `TC-MOBILE-013` 分别核查编辑器多一行和控制状态偏差，保留可复现证据。
- [ ] 按 v2 §6/§8 和各原型建立“设计条目 → 参照截图/操作 → 当前用例 → native 回执 → 缺口”对照。固定源文件、窗口尺寸、缩放、字体和选区，分别保存参照与 TaOffice 的操作前后截图。对下表每个场景登记已有 case ID，缺项新增 native case；逐项核对完整的 AC 和 V 清单。对每条缺口记录负责模块、修复提交、对应平台和可重复验证的完成条件。[Word 原型](taoffice-prototype-word.html) · [Excel 原型](taoffice-prototype-excel.html) · [PPT 原型](taoffice-prototype-ppt.html) · [PDF 原型](taoffice-prototype-pdf.html) · [恢复原型](taoffice-prototype-recovery.html)

| 验收对象 | 本机 native 必测业务结果 |
| --- | --- |
| Word | 中文 IME、跨段选择、样式、查找替换、批注、表格、图片和文本框、节与分页、打印预览。读回内容和锚点，保留原有媒体、字段与复杂对象，重开后继续编辑。 |
| Excel | 输入、公式及跨表引用、选区与键盘、表签、行列插删、剪贴板、合并拆分、格式、冻结、筛选排序、图表和数据透视。检查离屏单元格、公式缓存、合并范围和媒体。用 WPS/Excel 再编辑并复存。 |
| PPT | 文本和图片、缩放命中、形状及连接器、层级、页面重排及隐藏/取消隐藏、母版、版式、备注、切换、动画和放映。按 presentation 关系解析实际页序，验证撤销、保存、重开和放映。 |
| PDF | 多文档、选择和标注、表单、页面操作、拆分、加密、涂黑/清理及离线 OCR。读回页序、字段、批注和保护状态，检查永久涂黑后的可提取内容，保留源文件与预期副本。 |
| 工作区及格式边界 | 新建各支持模板、中文命名、同名冲突、禁用插件、双击首开、原件/副本与取消、只读来源、旧格式转换与宏/签名保留。按真实声明检查 DOC/RTF/ODT、XLS/XLSM、PPT/ODP 等兼容路径。 |
| 数据与恢复 | 保存中外部修改、文件被锁、无写权限、空间不足、超限、连续保存、双窗口冲突、写入中断、重启后恢复、禁用/卸载/升级后数据所有权。用独立解析器核对原件、备份、草稿和副本。既有 Craft 的关闭保护和崩溃后自动草稿是两项能力，后者仍需交付并验收。 |
| 其它模块与桌面交互 | 复验 Visio 的真实图形及菜单、Project 的交换文件/甘特图、Image 和关联文件打开，按 v2 补原应用继续编辑证据。逐个新控件检查键盘、IME、焦点、忙/错/禁用、浅深主题、字号端点、独立窗口。通过平台原生入口检查 Ctrl/Cmd 快捷键及 macOS 应用菜单。 |

- [ ] 对独立工作区和文件浏览器新建补足 native 对照。覆盖所有已声明模板的上下文菜单、命名/取消、中文输入、同名处理、实际写入目标目录、关联模块可打开并保存。130 已有 browser 用例，须核对对应 native 业务结果。
- [ ] 按 v2 的 AC-07/08 核对归档和其它文件消费者受核心变更的影响。验证支持格式的列出/解压、新建或保存副本、密码错误、取消及恢复。复核 Image、Video 等共享宿主消费者的打开、关闭、禁用及主视图交互。AC-13/14/17 记录 Project 交换文件、Visio 和 diagrams.net 可继续编辑的范围及原应用证据。
- [ ] 按 AC-09/10 复验 Vault 原件备份、时间线、恢复、跨窗口互斥及崩溃草稿。核对升级前创建的数据、禁用后重新启用、卸载保留数据及用户明确删除的边界。按 AC-11/12 检查旧格式的可编辑/只读提示、转换后的保存目标、含宏内容及签名状态。

### 3. 完成最终候选的隔离 native 回归

当前推送用于交接。接手后先在隔离环境完成最终候选的 native 回归，适用选集全绿后再推送该候选并执行第 4 节。以用例目录、功能清单和 CI 策略生成并保存最终候选的选集，覆盖全部适用的 TaOffice、关联 Notepad 和文件浏览器、受影响的核心及模块生命周期与恢复、`ui-contract` 和完整 `crash-regression`。逐项对应需求补齐用例，处理失败、意外跳过及缺失的回执。仅限特定系统的行为登记适用平台，由对应系统实测。[native 指南](../.agents/skills/qa-ui-auto/references/native-testing.md) · [崩溃回归选集](../qa-ui-auto-tests/ci/crash-regressions.md) · [功能清单](../qa-ui-auto-tests/feature-list.md)

1. 使用仓库 QA 工具，按本机系统配置 Python 模块查找路径、签名 fixture 与桌面驱动。构建命令为 `python .agents/skills/qa-ui-auto/scripts/native_build.py --release`。开发中先复用匹配构建跑受影响的用例，最终依据源码和包身份复核。浏览器预览和 dry-run 只用于定位或检查用例。
2. 例如 `python -m qa_ui_auto run --mode native --filter TC-TAOFFICE-177 --require-pass` 可单跑 PPT。用相同入口分批跑完整适用选集，并单独核对 `--tag ui-contract` 与 `--tag crash-regression`。对每项用户手测问题保留截图、真实文件副作用和 `assert_no_runtime_errors`。保存源码 SHA、核心及模块身份、case/选集摘要、平台、回执和分片汇总。
3. 按 v2 V-05 用相同条件测基线和候选的 p50/p95。至少包括冷启动、首次到可编辑、输入/滚动到首帧、保存到落盘、PDF 切换、连续开关内存和大文件。核对 v2 预算，如首次可编辑 p95 相对基线 +200 ms 以内、输入首帧 p95 ≤33 ms、≤10 MB 文档持久保存 p95 ≤800 ms、适用 RPC 往返 p95 ≤120 ms、连续开关标签 20 次后的常驻内存增幅 ≤15%。使用真实时间边界，单步自动化等待时长另记。
4. 每完成一项修复、用例迁移或验证批次就做 Conventional Commit checkpoint，记录证据与余项。提交前跑 `pnpm check:refactor`、相关单测和 `PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -m qa_ui_auto.audit --gate`，按改动更新模块清单、测试与 testid 目录、迁移/备份 fixture、签名构建输入。及时清理已核验的下载压缩包、临时测试配置及过期产物，保留回执、关键截图、失败件、必要的读回文件和摘要。

### 4. 跨平台与生产发布

- [ ] 本机上述选集全绿后推送带 checkpoint 的分支，用同一 SHA 触发 `.github/workflows/qa-ui-auto-platforms.yml`。首轮指定 `scope=selected`、`head=<候选完整 SHA>`、`platforms=windows,macos`、`modes=native`、`native_release=true`，通过 `case_ids` 或标签传递完整受影响选集。随后按 v2 V-03 补齐发布适用的托管平台、架构和 browser/native 矩阵。逐片核对记录，修复后回到本机重跑并提交新 checkpoint，再验证该 SHA。
- [ ] 用 WPS 和 Microsoft 365 原应用打开候选的保存件，检查修复提示、可编辑性、打印/放映、未改内容，再复存并独立读回。设计中依赖 Microsoft Project、Visio 等原应用的 AC 逐项保留证据；缺少对应应用或系统时登记待办，安排可用平台完成。
- [ ] 按 v2 V-06 和仓库 G1～G11 补齐同源 GitHub 发布回执，覆盖宿主签名与系统权限、Windows 保护、Linux noexec、帧性能、强退清理、启停、包/目录防篡改、core-only 依赖、RPC、profile 与 re-exec。走真实安装、升级、回退和数据恢复，验证独立插件版本与旧 core/模块兼容范围。每个门禁记录候选 SHA、runner、包身份及原始证据。[模块化发布要求](../AGENTS.md) · [G1～G11 工作流](../.github/workflows/qa-modular-gates.yml)
- [ ] 按变更归属复核 core 和插件发布 workflow。核心及模块一起变更时，在同一草稿发布核对两套资产。每个模块声明的平台均应有独立包、签名与 SHA256SUMS。验证升级目录序号、保留其它模块与 legacyUpgrade 名册、核心安装包及更新签名。先上传并验证所有引用资产，再发布签名 `modules.json` 和 `latest.json`。完成安装升级回验、最终回归汇总及回退验证后，按项目发布流程上生产。[模块发布工作流](../.github/workflows/release-modules.yml) · [批量模块发布工作流](../.github/workflows/release-modules-batch.yml)

## 用户手工测试问题逐项跟踪

用户使用的是 **QA 编译版**。下表的系统名表示已有回执或特定待测平台，接手可以使用任一受支持的本机桌面系统。用例编号省略的前缀为 `TC-TAOFFICE-`。

| 用户观察与预期 | 已落地的变更及证据 | 下一次签收要看到什么 |
| --- | --- | --- |
| Word、Excel、PPT 修改原件后点保存或 Ctrl+S 弹出文件选择框 | `dc745b9ad`、`484015e29`。175～177 在 Linux、Windows、macOS 均已验证原路径保存。用例走工具栏、取消另存、关闭重开、Ctrl/Cmd+S，再解析磁盘上的 OOXML。 | 最终候选重跑三个入口。用只读、旧格式转换、权限失败、原件外部变化和保存冲突样本验证正确分流，核对原件、副本、备份及选区。 |
| 每开一个 PDF 都有重复标签，打开也慢 | `57633feba`、`c3e3105dd` 改为一个编辑器、一排文档标签。`29b4fb411` 并行读取 PDF 和初始化编辑器，快速切换时仅采用当前标签的激活回执。178 覆盖同名文件、同路径重开、关闭及另存取消、保存读回。 | 在最终候选完成三系统验证。macOS 优先确认点击画布后 Cmd+Shift+S 打开系统保存面板。记录首份打开、第二份打开、已打开文档切换和连续关闭后的内存，并与改动前同样本比较。 |
| Windows 上 Word、PPT 明明有中文字体，仍提示下载或安装 | `a36845a6c` 使用 DirectWrite 按本地化字族选择常规字面，并从 TTC 返回系统选中的单个字面。基线 181、182 使用真实 DOCX、PPTX 验证「新宋体」，两套编辑器只报告缺失的对照字体。 | 在最终候选重跑 181、182，关联 Windows 原生截图和引擎字体列表。 |
| Word、PPT 第一次打开到出现字体提示等待很久 | 已优化 Windows 字面选择。当前仍会提取文档和主题的字族，按需逐个请求。181、182 可记录编辑器就绪时的观测值。 | 分开测首次和再次打开、全字体齐全和确实缺字体。从用户打开动作计到首次可编辑及提示出现。分解模块读取、WASM 初始化、字体查找/传输、文档解析。现有就绪观测值不能单独给出首开提速结论。 |
| 视图底部多一排“打开”等宿主按钮 | `dc745b9ad` 移除了重复操作栏。175～178 含宿主工具栏不可见断言。 | 逐个核对四个编辑器的空视图、已开文件和窄窗口。保留文件浏览器、主菜单的打开入口，以及键盘访问。 |
| 视图上方出现 `Original save status · busy: Module lifecycle timed out; retry the operation` | `b08789c69` 把大型已签名资源的校验和读取移出全局生命周期锁，返回前复核启用状态和版本。Rust 专项覆盖读取期间的文档访问及返回前的撤销。 | 运行 `reading_a_signed_frontend_allows_document_access_and_checks_revocation_before_returning`，再用 native 同时加载大模块及打开可写文件，验证初次保存租约、禁用/切换版本、失败提示和重试。 |
| Word、Excel、PPT 上方功能区应可折叠 | `666aad2e3` 为 DeckCraft 的展开和折叠保留各自的布局测量，避免展开后命令行继续被裁切。`fe57411fb` 增加保存重开后的第二次折叠验证。 | 175～177 核对画布尺寸恢复，在 177 中点击展开后的「新建幻灯片」，保存并从原路径读回页数。 |
| Word、Excel、PPT、PDF 都要跟随系统语言 | `a7be78919` 接入系统语言优先列表、应用显式选择和热切换，随包提供中文菜单字形。175～178 覆盖编辑后切换中英文。 | 四应用均验系统首选语言、手动覆盖、切回系统、实时切换保留文件/修改。核对实际菜单、子菜单、主要命令、对话框与缺字，补齐 PPT 等可见译文。 |
| 启用多个插件后 Taomni 启动慢，希望首次使用再加载 | `dc745b9ad` 延后模块发现和首次视图挂载。180 现声明退出确认，并在隔离 QA 配置中显式选择 Vault 按需解锁。更新后的用例待实跑。 | 同一配置安装启用四插件后真正退出和重启。欢迎页就绪时检查编辑器数和资源请求均为零。打开 Word 后仅有 Word 的编辑器及 WASM。补测其它插件首次使用、恢复上次打开的标签、启停和独立窗口，测启动耗时。 |
| Visio 双击 draw.io 图形编辑时乱跳，菜单出现在画布下方 | 179 通过 Linux、Windows、macOS native。系统指针打开顶层菜单及子菜单，双击图形修改标签，检查位置和文件。 | 最终候选复跑 179；核对缩放、滚动、窗口尺寸变化后的菜单位置、编辑框位置、Esc、焦点和保存重开。 |
| Notepad 左上方“Notepad”独占一行，横向菜单希望改成“三” | `2392504c5` 移除独立标题，`0ac7edec1` 把常用菜单归入左端“三”。`TC-NP-108` 覆盖工作区首行布局。 | 从空工作区、已有文件和新标签进入，验证首行位置、窄窗口、分类及键盘导航。Office 四应用及 Visio 同样复验左端“三”、子菜单和上移后的工具栏。 |
| Notepad 像 Notepad++ 一样高亮，按文件名自动选语言 | `d51c38a32` 复用 Code Workspace 语法，提供自动、手动选择。`TC-NP-109` 覆盖自动识别与切换，`TC-NP-110` 覆盖 16 种已打包语法的实际着色。 | 最终候选重跑 `TC-NP-108`～`110`，检查文件名识别、手动覆盖后回自动、未知扩展名回普通文本，以及中文输入。 |

### 已有回执如何复核

- GitHub `47387779142` 第二次尝试使用 `484015e29`。原路径保存和 Visio 专项在 Windows、macOS 通过，**整个工作流失败**。八个分片汇总为 Windows 96 通过、36 失败，macOS 93 通过、38 失败。该运行的 PDF 用例早于共享编辑器改动。[保存与 Visio 的运行](https://github.com/engcapa/taomni/actions/runs/47387779142)
- GitHub `47452786107` 使用 `c3e3105dd`。Windows 分片 1 的 178 通过，macOS 分片 1 在第 32 步系统保存面板失败，页面仍为待保存。Windows 汇总为 95 通过、37 失败，macOS 为 89 通过、42 失败。该次运行早于字体、语言和冷启动新用例。[共享 PDF 的运行](https://github.com/engcapa/taomni/actions/runs/47452786107)
- GitHub `47465856602` 使用 `ffda56bc7`。Windows 的 181 和 182 均读到「新宋体」且只报告对照字体。基线 180 在三个系统均停在退出确认。macOS 的 178 仍失败于保存面板。Linux 和 Windows 各为 97 通过、38 失败，macOS 为 89 通过、43 失败。[基线运行](https://github.com/engcapa/taomni/actions/runs/47465856602) · [Windows Word 字体分片](https://github.com/engcapa/taomni/actions/runs/47465856602/artifacts/15912760703) · [Windows PPT 字体分片](https://github.com/engcapa/taomni/actions/runs/47465856602/artifacts/15912134505)
