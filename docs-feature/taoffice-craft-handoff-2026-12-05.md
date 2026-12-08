# TaOffice Craft 接手与生产验收清单 · 2026-12-05

## 最新进展与待办 · 2026-12-08 凌晨（任务 1 收口 + 批次 D 迁移 + 任务 3 起步）

分支 `feat/taoffice-craft-embed`，当前 `HEAD` 为 `cbfdcce06`（已推送至远端，工作区另有本地 Word 批次提交 `feffc546c`、`02090540e` 已包含在推送中）。模块版本仍为 Word **0.6.49**、Excel **0.4.62**、PPT **0.3.58**、PDF **0.3.41**、Visio **0.4.9**、Project **0.6.8**（本轮无产品版本变更；唯一的生产代码变更是 `DocumentRecoveryDialogs.tsx` 焦点修复）。

### 本轮已完成（检查点）

| 提交 | 内容 |
| --- | --- |
| [`1ad8838ae`](https://github.com/engcapa/taomni/commit/1ad8838ae) | 产品修复 089：`DraftRecovery` 在草稿列表异步到达后将焦点从 Cancel 回退修正到 Preview，附单测 |
| [`e1b912e53`](https://github.com/engcapa/taomni/commit/e1b912e53) | 任务 1 修复：113 定位、139/140 页眉文本框读回 + 命令搜索延时、103/070 搜索时序、186 宏模态消息框定因（新增 `message_text`）、053 IME 提交、183 回点画布、061 预算、111 reload 超时参数 |
| [`861868a9c`](https://github.com/engcapa/taomni/commit/861868a9c) | **批次 D 迁移完成**：扩展 `steps/pdfcraft.py`（zoom/fit/layout/dialog + `drag_pdfcraft_page`）、新增表单/标记/拆分/提取/脱敏读回检查器；重写 079/080/091/099/100/145/147；退役 `TC-UIC-DLG-pdf-{protection-native,split-browser,split-native}` 并新增 `TC-TAOFFICE-198`～`200` |
| [`feffc546c`](https://github.com/engcapa/taomni/commit/feffc546c) | 任务 3 起步：107/108 DOCM 只读、163 跨段选择迁至 WordCraft |
| [`02090540e`](https://github.com/engcapa/taomni/commit/02090540e) | 任务 3 起步：021/022 Word 编辑与副本保存迁至 WordCraft |
| [`cbfdcce06`](https://github.com/engcapa/taomni/commit/cbfdcce06) | 两轮聚焦复验的残余修复（PdfCraft 面板键入时序、113 查找后 Escape+Home、186 双 Mod+Home+A2 断言、139 header5、039 新建文件菜单路径、083 面板导航、087 回焦 Escape、141 双击粗体 + ET 谓词、075 改重应用 Fade、085 预算） |

### 最新 GitHub 回执核查（47861885116 / 47877848454）

| 运行 | 源码 SHA | 结果摘要 | 原始资产 |
| --- | --- | --- | --- |
| [47861885116](https://github.com/engcapa/taomni/actions/runs/47861885116) | `e1b912e53` | Browser selected 132/平台（含 crash-regression）：Linux 118 过/14 败、Win 114/18、macOS 55/11（shard2/3 取消 infra）。任务 1 中 053/061/089/183/186 在 Linux/Win 通过；113/139/070/103/111 残余失败已在 `cbfdcce06` 定因修复 | [汇总](https://github.com/engcapa/taomni/actions/runs/47861885116/artifacts/16084587981) |
| [47877848454](https://github.com/engcapa/taomni/actions/runs/47877848454) | `c5b981d37` | Browser Linux 119/13、Win 117/15、macOS 114/17（仅 FILE-OPEN-008 infra 缺失）。任务 1 的 053/061/070/089/103/111/183 三端全过；186 仅 Win/macOS 失败（已定因修复）；批次 C 首次 CI 失败（039/075/083/085/087/095/141）与批次 D 浏览器失败（079/091/099/145/147）已在 `cbfdcce06` 定因修复 | [汇总](https://github.com/engcapa/taomni/actions/runs/47877848454/artifacts/16090998887) |
| [47894044401](https://github.com/engcapa/taomni/actions/runs/47894044401) | `cbfdcce06` | Browser 132/平台：Linux 119/13、Win 117/15、macOS 114/17（无 infra 缺失）。任务 1 的 053/061/070/089/103/111/113/141/163/183/186/198 三端全过；021（缩放/表格首字丢失）、039（新文件菜单）、053 macOS（`DOC reviewed` 落到文首）、070 macOS（文本框点位不可见）、075（双 Fade 节点）、079/099/145/147（PdfCraft 面板首字丢失）、083/087（DeckCraft 焦点）、107（`part_texts` 空）、139（ET 谓词语法）、085（画廊搜索超时）已在 `7a9e28cbe` 定因修复 | [汇总](https://github.com/engcapa/taomni/actions/runs/47894044401/artifacts/16097552945) |
| [47905111131](https://github.com/engcapa/taomni/actions/runs/47905111131) | `7a9e28cbe` | Browser：Linux 122/13、Win 114/21、macOS 全部分片取消（infra；仅 FILE-OPEN-008 缺失）。任务 1 的 053/061/070/089/103/111/141/163/183/186 在 Linux/Win 通过；021/039/053/070/079/083/085/087/091/099/107/113/139/145/147 残余失败已在 `28861de20` 定因修复 |
| [47921638628](https://github.com/engcapa/taomni/actions/runs/47921638628) | `28861de20` | Browser 三端全执行（无 infra）：Linux 122/13、Win 122/13、macOS 118/17。039/075/089/091/103/111/141/163/183/186/198 三端通过；021（缩放未执行）、039 通过、053（compose 焦点）、070（Win 超时）、079（quick_tool 未复位）、083（备注未落地）、085（画廊超时）、087（Undo 未生效）、095（macOS dirty）、099（无下载）、107（缩放未执行）、111（macOS 替换文本为空）、113（macOS 选区为空 + Win 超时）、139（footer5 文本为空 + Win 超时）、145/147（面板首字丢失）残余已在 `1fd9e80f7`/`28861de20` 之后继续定因（见下「sandbox 崩溃修复」同批提交），待下一轮派发验证 | [汇总](https://github.com/engcapa/taomni/actions/runs/47921638628/artifacts/16112079502) |

**Sandbox 启动崩溃/假死修复（`1fd9e80f7`，本机原生已验）**：真实 qa 二进制上确认大 Wasm 在 WebKitGTK/JSC B3 编译时可因分配上限崩溃 sandbox WebProcess，宿主原 60s 看门狗只在连接前生效且失败态仅底部小行、无本地化。本轮改动：`CraftViewer` 看门狗在每条端口消息时重置（craftFrame 编译期间 250ms 心跳 `starting`），超时消息本地化，failed 态改为全幅遮罩 + 既有 Retry testid；QA 诊断钩子 `taomni.craftOpeningTimeoutMs` / `taomni.craftHangWasm`（一次性）。新增浏览器用例 TC-TAOFFICE-201 与原生用例 TC-TAOFFICE-202；**202 已在本机真实原生通过**（本地签名 Word 0.6.50 包 + QA release 二进制，receipt `receipt-run-20261208-094504-241511319`，34s）。模块版本：Word **0.6.50**、Excel **0.4.63**、PPT **0.3.59**、PDF **0.3.42**。注意仓库 dist 中 Wasm 大小为 Word 98.7MB / Excel 56.7MB / PDF 166MB，与现场日志的 55/95MB 标签不一致，引用时以实际部署包为准；PDF 166MB 在 CI 可正常打开，说明该崩溃与函数级 B3 规模及本机 WebKitGTK 配置相关，而非总字节数线性触发。

关键定因（均有失败截图/汇总为据）：186 是 GridCraft 宏模态消息框吞掉全部导航键；113 是 `Ctrl+Down` 在修改后文档中落点漂移；PdfCraft `Mod+k` 后立即键入会丢首字符（执行错误命令或面板不关）；139 的 header5/footer5-6 同样被 WordCraft 重写；075 的双 Fade 节点来自 Redo 重应用；141 标题本就粗体需切换两次；039 的 End/PageDown 落在备注区不导航。

### 待办（按序，接下文第 49 行起的原待办）

1. 收取 **47894044401** 三端 Browser 回执，收敛残余失败至 0（重点：079 对话框可观测性、099 Split 按钮定位、145/147 面板时序、186 Win/macOS 编辑器时序、083/087 焦点、039 新建文件菜单、085 形状画廊搜索耗时、095 macOS 图片插入、141 macOS Font 对话框）。
2. 派发 **批次 D Native**（080/100/199/200 + 108/022）三端签名 Native，期间勿向分支推送以免取消 macOS 签名任务。
3. 继续任务 3 剩余 43 例：Word 153/154/158/161、Excel 29 例（保留 049/050）、PPT 155/156/159、PDF 007/008/017/018/146/148。
4. 完整无中断三端 Browser + 签名 Native 全量验收（`tags=taoffice,ui-contract,crash-regression` + NP/FILE-OPEN 附加集）收敛至 0 后，再执行 P3-1 清理、hosted runner 性能测量与同一最终候选 SHA 的 G1～G11 / 原应用兼容性签收（见下文原待办 4～7）。

## 最新进展与待办 · 2026-12-07 深夜

分支 `feat/taoffice-craft-embed`，当前 `HEAD` 为 `2aecb98e42f72c4989958084383a8ab067a87a97`（已推送至远端，工作区干净，已清理本地 `qa-ui-auto-report/` 与临时产物；磁盘余量 `/` 18 GiB、`/data-raw-ssd` 17 GiB）。最新产品检查点为 `3029c542c1c06cbbd30215954b7c1b497184fdd2`，对应模块版本为 Word **0.6.49**、Excel **0.4.62**、PPT **0.3.58**、PDF **0.3.41**、Visio **0.4.9**、Project **0.6.8**。批次 B（Excel `ui-contract` 10 例）与批次 C（PPT `ui-contract` + `039` 共 21 例）已完成迁移并通过本地全量静态/单测/dry-run 门禁，尚未发起包含 `f8478e8b8` 与 `2aecb98e4` 的新三端验收。[当前 HEAD](https://github.com/engcapa/taomni/commit/2aecb98e42f72c4989958084383a8ab067a87a97) · [最新产品检查点](https://github.com/engcapa/taomni/commit/3029c542c1c06cbbd30215954b7c1b497184fdd2) · [当前分支](https://github.com/engcapa/taomni/tree/feat/taoffice-craft-embed)

### 本轮已完成（检查点 #8～#10）

| 提交 | 内容 |
| --- | --- |
| [`3029c542c`](https://github.com/engcapa/taomni/commit/3029c542c1c06cbbd30215954b7c1b497184fdd2) | 产品与非遗留 QA 修复：① Windows 181/182 粗体字面与预算修复（`documentFonts.js` 按实际脚本限载一个主题字族并优先 Hans；`CraftViewer.jsx` 对 TTC 载荷做采样指纹去重，避免别名重复扣减 96 MiB 预算；`craftFrame.js` 优先加载显式粗体/斜体）；② macOS 054/060 另存取消焦点恢复（`CraftViewer.jsx` 在 `phase !== 'saving'` 提交后恢复触发按钮焦点）；③ `deckcraft.patch` 补齐 View 功能区 `Slide Master`/`Handout Master`/`Notes Master` 单行中文 `i18n::t_flat` 词条与单测；④ 升级模块版本至 Word 0.6.49 / Excel 0.4.62 / PPT 0.3.58 / PDF 0.3.41；⑤ 修复 `craft_menu_input.py` 活动工作区 iframe 选择、`craft_canvas_text.py` 区域 OCR PSM 3 回退，以及 034/053/059/103/119/125/175/176/186 |
| [`f8478e8b8`](https://github.com/engcapa/taomni/commit/f8478e8b8d32caaac0872da1b6a79ad7b5b38d78) | **批次 B（Excel `ui-contract` 10 例）迁至 GridCraft**：新增 [steps/gridcraft.py](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/steps/gridcraft.py)（`assert_gridcraft_state`、`assert_gridcraft_cell`、`click_gridcraft_pivot_field`）、[test_gridcraft_steps.py](../.agents/skills/qa-ui-auto/scripts/test_gridcraft_steps.py) 及 OOXML `c:` 图表命名空间；迁移 072/073（筛选）、093/094（柱状图）、097/098（表排序）、105/106（表+数据透视表刷新）；退役旧 DOM 弹窗 `TC-UIC-DLG-excel-find-{browser,native}` 并替换为 GridCraft 查找替换用例 `TC-TAOFFICE-192`/`193` |
| [`2aecb98e4`](https://github.com/engcapa/taomni/commit/2aecb98e42f72c4989958084383a8ab067a87a97) | **批次 C（PPT `ui-contract` + `039` 共 21 例）迁至 DeckCraft**：新增 [steps/deckcraft.py](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/steps/deckcraft.py)（`assert_deckcraft_state`、`select_deckcraft_tab`、`click_deckcraft_gallery`、`drag_deckcraft_slide`、`choose_deckcraft_file`）与 [test_deckcraft_steps.py](../.agents/skills/qa-ui-auto/scripts/test_deckcraft_steps.py)；`click_craft_canvas_text` 新增 `offset: {dx, dy}` 以定位无文字图标的 `Shapes -> Lines` 连接线瓷砖；迁移 039（保留 `p0`/`crash-regression`）、075～078、081～088、095/096、141/142；退役 `TC-UIC-DLG-ppt-{slide-show,picture-align}-{browser,native}` 并替换为 `TC-TAOFFICE-194`～`197` |

`2aecb98e4` 本地已通过：33/33 QA 快速单测（`test_deckcraft_steps`、`test_gridcraft_steps`、`test_wordcraft_steps`、`test_craft_canvas_text`、`test_dev_contract`）、35/35 `test_ci_selection`、批次 B/C 全部 Browser 与 Native dry-run、`qa_ui_auto.ui_contract_gen --check`、`qa_ui_auto.audit --gate`（无基线回归）、`pnpm check:refactor`（6241 文件，空桌面 UI lint 基线）。

### 最新 GitHub 回执核查（47823206533 / 47826815481 / 47837830819）

| 运行 | 源码 SHA | 选集 SHA-256 | Browser（通过/失败/跳过） | Native 说明 | 原始资产 |
| --- | --- | --- | --- | --- | --- |
| [47823206533](https://github.com/engcapa/taomni/actions/runs/47823206533) | `4ad74a37a` | `2d60f7ca54d90c877d4c41234001a4125ca952d59a305c2664ba657ef08a6f8d` | Linux 106/26/0 · Win 105/27/0 · macOS 102/29/0（macOS 2 项 infra） | 3 端均为 0/0/8 infra（上游构建取消/缺失） | [选集](https://github.com/engcapa/taomni/actions/runs/47823206533/artifacts/16061303091) · [汇总](https://github.com/engcapa/taomni/actions/runs/47823206533/artifacts/16068253538) |
| [47826815481](https://github.com/engcapa/taomni/actions/runs/47826815481) | `94829d561` | `b75b33ede84ace13507e8fa43eb975cbc8ed5410007aeee9c1ea50c1540ca0b0` | Linux 107/25/0 · Win 105/27/0 · macOS 105/27/0 | 3 端均为 0/0/8 infra（上游构建取消/缺失） | [选集](https://github.com/engcapa/taomni/actions/runs/47826815481/artifacts/16063291568) · [汇总](https://github.com/engcapa/taomni/actions/runs/47826815481/artifacts/16069807826) |
| [47837830819](https://github.com/engcapa/taomni/actions/runs/47837830819) | `3029c542c` | `e8435de660bff03e74eb70225194aa32463aaebded0c2482372f4965e3849c0f` | Linux 104/28/0 · Win 105/27/0 · macOS 103/29/0 | 88 job 成功，但 `build-macos`、`signed-taoffice-excel (darwin-aarch64)`、`signed-taoffice-project (darwin-aarch64)` 被取消，致三端 Native 分片未产出（各 8 项 infra 错误） | [选集](https://github.com/engcapa/taomni/actions/runs/47837830819/artifacts/16067953355) · [汇总](https://github.com/engcapa/taomni/actions/runs/47837830819/artifacts/16073750920) |

- `47837830819` 的 9 个 Browser 分片全部完成。扣除当时尚未迁移的批次 B/C/D 旧 DOM 用例后，剩余 **10 项非遗留 Browser 失败**（已初步定位根因，待下一轮统一修复）：
  - **`TC-TAOFFICE-113`（三端）**：第 95 步 `selection_text` 期望 `'Owner '` 实测 `''`（`para.heading1 -> Mod+z` 后仅按了一次 `Control/Alt+ArrowDown`，需像第 24–26 步一样先 `Mod+Home` 再两次 `Control/Alt+ArrowDown` 精确定位第 2 段）。
  - **`TC-TAOFFICE-139`（三端，并同步核查 `140`）**：Linux 报 `Changed or missing original nodes in word/header1.xml: .//w:p`（WordCraft 保存时会重写带锚定文本框的 `header1.xml`，应参照通过的 `070` 改用 `xml:` 文本断言替代 `preserve_xml`）；macOS 报 `F10 -> q -> view.zoom100` 后 `zoom` 仍为 `0.9`；Windows 报 `F10 -> e -> f` 后未等 `assert_wordcraft_state: {dialog: find}` 即输入导致丢首字母 `'ork and schedule.'`。
  - **`TC-TAOFFICE-103`（Linux 超时 / macOS `comments_count` 实测 `[]`）与 `TC-TAOFFICE-070`（Windows `Locator.click` 超时）**：`F10 -> q` 与后续 `type:` 之间缺少等待/节拍（Windows 103 已通过），需为 `F10`/`q` 留出状态就绪或稳定延时并核对 `review.newComment` / `view.onePage`。
  - **`TC-TAOFFICE-186`（三端）**：第二个含 VBA 的工作簿 `macro-workbook-as-xlsx.xlsx`（原始 `activeCell="C4"`，含 `xl/vbaProject.bin`）在 `Mod+Home -> ArrowDown -> F2 -> type: q` 后 `assert_gridcraft_editor` 观测到 `None`；需查阅 GridCraft 对 VBA 工作簿的 UI 行为（`storytold/gridcraft` `crates/ui-egui/tests/it/interaction.rs:1528+` 与 `app/files.rs`）确认是否弹出宏横幅或拦截 `F2` 编辑。
  - **`TC-TAOFFICE-089`（Linux / macOS）**：`reload_window` 后 `assert_focus_on [data-testid="document-draft-preview"]` 为 `False`，需核查 [DocumentRecoveryDialogs.tsx](../src/components/viewer/DocumentRecoveryDialogs.tsx) 中 `initialFocus` 在草稿列表尚未就绪或按钮禁用时回退到 `document-recovery-cancel` 的时序问题。
  - **`TC-TAOFFICE-053`（macOS：`17px` 字号切换后编辑未触发 `viewer-tab-dirty`）、`TC-TAOFFICE-183`（macOS：`Meta+s` 未弹出 `taoffice-document-save-conflict`）、`TC-TAOFFICE-061`（Linux：总超时余量仅剩 `2192ms` 致等待 `saved` 超时）、`TC-TAOFFICE-111`（Windows：重载等待 `#root > *` 超时）**：需一并复核 macOS Browser 焦点/快捷键与超时预算。
- **签名 Native 仍无完整绿单**：因三轮运行的 macOS 构建任务均被取消（并发/队列），`3bab0df70` 与 `3029c542c` 的全部签名 Native 修复（PDF 034/065/074/092、Word 071/104/112/114/119/125/140/150/175、Excel 176/190/191、PPT 040/054/060/069/177、Windows 181/182 粗体、macOS `TC-EXPLORER-013`/`TC-FILE-OPEN-006` 串扰）尚未收到三端签名 Native 回执。**后续调度签名三端运行时避免在 Native 构建排队期间继续推送提交触发并发取消。**

### 旧用例清理盘点（当前剩余）

代码层面 `taoffice-word`/`taoffice-ppt`/`taoffice-pdf` 的 `renderer/` 仅剩 `CraftEntry.jsx` + 旧格式转换器/`PdfPasswordDialog.jsx`；仅 `taoffice-excel/renderer/` 仍保留约 25 个旧编辑组件及 `049`/`050` 所需的 `CompatibilityWorkbook.jsx`。用例层面剩余旧选择器分布如下：

- **批次 B（Excel `ui-contract` 10 例）**：已完成（`f8478e8b8`）。
- **批次 C（PPT `ui-contract` + `039` 共 21 例）**：已完成（`2aecb98e4`）。
- **批次 D（PDF `ui-contract` 10 例 — 下一步优先）**：`079`/`080`（保护/密文脱敏/清理）、`091`（Browser PDF 草稿恢复）、`099`/`100`（Organize Pages 拆分/提取/合并）、`145`（文本批注高亮/下划线/删除线）、`147`（阅读工具手型/选字/旋转/缩放），以及退役 `TC-UIC-DLG-pdf-{protection-native,split-browser,split-native}` 并替换为 PdfCraft 用例 `TC-TAOFFICE-198`～`200`（**保留**活跃 React 对话框 `TC-UIC-DLG-pdf-password-{browser,native}` 及已迁移的 `074`/`092`/`187`）。已核对固定版 `storytold/pdfcraft@1955e563` 的命令集（`protect.*`、`redact.*`）与 `docInspect()` 字段（`quick_tool`、`pages_on_screen`、`organize`、`selected_pages`、`fit`/`layout`）。
- **其余 48 个非 `ui-contract` 遗留 Office 用例**（最终全量跑 `tags=taoffice,ui-contract,crash-regression` 前必须全部迁移或审定退役）：
  - Word（9）：`021`、`022`、`107`、`108`（DOCM）、`153`、`154`、`158`、`161`、`163`。
  - Excel（29，**保留 `049`/`050` 兼容大表**）：`015`/`016`、`019`/`020`、`035`/`036`、`063`/`064`、`109`/`110`（XLSM）、`133`/`134`、`137`/`138`、`143`/`144`、`151`/`152`、`157`、`160`、`162`、`165`–`166`、`168`–`173`。
  - PPT（3，`039` 已迁）：`155`、`156`、`159`。
  - PDF（6）：`007`、`008`、`017`、`018`、`146`、`148`。

### 待办（按序）

1. **修复 `47837830819` 的 10 项非遗留 Browser 失败**：收口 `113`、`139`/`140`、`103`、`070`、`186`（查清 GridCraft 对 `xl/vbaProject.bin` 的交互）、`089`（`DocumentRecoveryDialogs.tsx` `initialFocus` 时序）、`053`、`183`、`061`、`111`，并同步确认 `TC-015` 的 `unreviewed` 标记。
2. **完成批次 D（PDF `ui-contract` 10 例）迁移至 PdfCraft**：扩展 [steps/pdfcraft.py](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/steps/pdfcraft.py)（如需读取缩放/旋转/保护状态或页面拖拽），迁移 `079`/`080`、`091`、`099`/`100`、`145`、`147`，退役 `TC-UIC-DLG-pdf-{protection-native,split-browser,split-native}` 并新增 `TC-TAOFFICE-198`～`200`（保留 `TC-UIC-DLG-pdf-password-*`），通过本地单测、dry-run、`ui_contract_gen --check`、`audit --gate`、`pnpm check:refactor`、`test_ci_selection` 后提交推送。
3. **迁移/清理剩余 48 个非 `ui-contract` 遗留 Office 用例**：逐批处理 Word(9)、Excel(29，保留 049/050)、PPT(3)、PDF(6)，确保 `tags=taoffice,ui-contract,crash-regression` 全集不再依赖任何退役的 `taoffice-{word,excel,ppt,pdf}-*` DOM 选择器。
4. **发起完整无中断的三端 Browser + 签名 Native 验收**：在批次 A～D、非遗留修复与 48 例迁移完成后，发起三端 `qa-ui-auto-platforms.yml`（`modes=browser,native`、`native_release=true`），期间避免并发推送中断 macOS 签名任务；全量核验 `3bab0df70` 与 `3029c542c` 的签名 Native 修复（加密 PDF 065/074/092、Word 071/104/112/114/119/125/140/150/175、Excel 176/190/191、PPT 040/054/060/069/177、Windows 181/182 粗体、批次 B/C/D 全部 Native 用例及 macOS `TC-EXPLORER-013`/`TC-FILE-OPEN-006` 串扰）并收敛至 0 失败。
5. **P3-1 清理遗留代码与选择器目录**（须在全部迁移用例 CI 绿单后执行）：审计 `DOC`/`RTF`/`ODT`、`XLS`/`XLSM`、`PPT`/`ODP` 与 `CompatibilityWorkbook.jsx`（049/050）等兼容消费方，删除 `src-tauri/plugins/taoffice-excel/renderer/` 中已退役的旧编辑组件与无用依赖/监听，清理 `feature-list.md` 与 `testid-catalog.md` 中的退役选择器，仅对确已退役项用 `--update-baseline --force` 更新 `coverage-baseline.json`；若产品代码变更则递增模块版本并过本地全量构建/格式/单测门禁。
6. **GitHub Runner 同样本性能测量（p50/p95）**：基于 hosted runner 原始产出统计并记录 `049`/`050`（Excel 兼容大表打开、并行、远程视口滚动、关闭后会话清理）、`181`/`182`（Word/PPT 冷热字体预取）与 `178` / v2 V-05 指标，写入本文档并附原始资产链接。
7. **同一最终发布候选 SHA 全量门禁与原应用兼容性签收**：
   - 将所有回执、摘要、性能数据写入本文档并形成**唯一最终候选 SHA**。
   - 在该 SHA 上跑齐三端 Browser + 签名 Native（macOS 覆盖 ARM64 与 `macos-15-intel`），选集 `tags=taoffice,ui-contract,crash-regression` + `case_ids=TC-NP-108,TC-NP-109,TC-NP-110,TC-FILE-OPEN-008`。
   - 在同一 SHA 上跑 `.github/workflows/qa-release-candidate.yml`（签名包安装、升级、回退、备份恢复）和 `.github/workflows/qa-modular-gates.yml`（**G1～G11**，逐项绑定源码 SHA、runner 镜像、包摘要与原始资产链接）。
   - 使用有授权的 WPS、Microsoft 365、Microsoft Project、Visio 打开/编辑/复存同一批实物并留证；全部通过后再按模块独立发布流程签收与发布。

### 约束与经验

- 本地仅做单测、契约、静态、格式、依赖边界与构建检查；Browser、Native、安装、升级和签名验收走 GitHub Actions。按分片在内存中核对原始回执（避免解压大附件撑爆本机 17～18 GiB 剩余空间），dry-run 后立即删除 `qa-ui-auto-report/`。
- 调度或运行含 Native 签名构建的 `qa-ui-auto-platforms.yml` 时，勿在构建排队期继续向同分支推送提交，避免并发策略取消 macOS 签名任务导致三端 Native 全部报 infra 错误。
- CI 的 `cargo fmt` 覆盖所有非 vendor 工作区 crate，务必 `-p` 列全所有改动 crate；重生成 Craft 补丁须 `git apply --index` + `git diff --no-ext-diff --no-color --abbrev=7 HEAD`；`craftFrame.js` 与 `documentFonts.js` 不得相互 import。
- 连接 GitHub 使用已登录的 `gh` 与代理 `HTTP_PROXY=http://10.1.0.80:3228 HTTPS_PROXY=http://10.1.0.80:3228`；带 `case_ids` 调度 `qa-ui-auto-platforms.yml` 时传 `scope=selected`；阶段性完成做英文详细 Conventional Commit checkpoint 并推送。

## 历史进展 · 2026-12-07 晚（3bab0df70）

分支 `feat/taoffice-craft-embed`。最新产品检查点 `3bab0df70369ccc4b3eba81e24a2f3c17f808305` 对应 Word 0.6.48、Excel 0.4.61、PPT 0.3.57、PDF 0.3.40、Visio 0.4.9、Project 0.6.8。两个较早提交的三端任务仍在 GitHub 排队或执行，最新产品检查点待发起签名三端验收。发布仍需完成下列生产门槛。[产品检查点](https://github.com/engcapa/taomni/commit/3bab0df70369ccc4b3eba81e24a2f3c17f808305) · [当前分支](https://github.com/engcapa/taomni/tree/feat/taoffice-craft-embed)

### 已完成（检查点 #1～#7）

| 提交 | 内容 |
| --- | --- |
| `c0cf224ad` | 修复 Craft OCR TSV `KeyError: 'level'`、macOS 键码，整理 PDF/Word/PPT 测试工具 |
| `512c7808c` | P2-1：Craft 菜单的关闭、切换文档委托工作区标签，脏文档走关闭保护 |
| `8f4fb4359` | P1-1：GridCraft、PdfCraft 宿主系统字体回退；主题字体按文档实际脚本过滤，修复 181/182 预算溢出 |
| `6c766fc2b` | macOS 撤销、重做、全选（⌘Z、⌘⇧Z、⌘A）路由到聚焦的 Craft 画布 |
| `09e028810` | P1-5：DeckCraft 完整简体、繁体中文词条 |
| `5492abc59` | P2-2：Project 大文件改为租约范围内的二进制临时文件和流式 MSPDI，缓冲内存 O(1) |
| `ea443cdeb` | 粘贴、输入法、输入时按需加载 CJK 回退字体（修复 040 豆腐块，DeckCraft 同步重绘）；Project fmt；macOS Notepad 备份串扰（`reset_native_renderer` 清 `<profile>/notepad`，解决 EXPLORER-013、FILE-OPEN-006/041、NP-109、TAOFFICE-052）；用例 040/053/054/059/112/125/176/186 与 PDF 密码对话框修订 |

本地已通过：Craft Vitest 22 项、QA 工具单测、`tsc`、`pnpm check:refactor`、`qa_ui_auto.audit --gate`、`cargo fmt -p <各改动 crate>`、WASM `cargo check` 与补丁 `git apply --index --check`。

### 三端基线 47796553423 已结束

`ea443cdeb` 的产品源码身份为 `923631d4bac2ba5c16988691f4eb07f9cdd600a56dc281b966934e34d601eb80`，选集摘要为 `a4ca43bed5175ec382b605f3990dbb109432cc1ab851f46a2bed41f26575ff80`。已核对 21 个分片的签名回执、用例摘要和汇总。构建、签名和执行任务均完成，门禁汇总有 213 条用例失败记录、0 跳过。Linux、Windows、macOS 的 Browser 通过/失败分别为 104/30、99/35、103/31，Native 分别为 108/37、106/39、99/41。[三端运行](https://github.com/engcapa/taomni/actions/runs/47796553423) · [选集](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16049635605) · [失败步骤与汇总](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16054062892)

- Project 027、055 在三端 Browser 通过，028 的重启恢复和 056 的大型 MPX 在三端签名 Native 通过。PDF 密码对话框两项、共享编辑器 178 和草稿恢复 188 在各适用平台通过。Excel 049/050、089/090 通过，GridCraft/PdfCraft 字体 190/191 在 Linux、Windows 通过。[Project Windows 056](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16053756045) · [macOS Native 028、178、188](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16055350280) · [Linux Native 050、191](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16053392632)
- 加密与普通 PDF 表单 065/074/092 在三端仍失败。074 的 macOS 独立读回出现 `RowProtected contactan`。Windows 独立读回通过，重开截图的带色字段显示 `Protected contact`，OCR 漏读。034 停在批注输入定位。优先复现表单选择、提交、保存与重开，继续检查 AES-128、权限、原件及恢复稿内容。[macOS 表单](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16054375189) · [Windows 表单与重开截图](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16053756045)
- 181/182 在 Linux 通过，Windows 加载了微软雅黑常规字面但未记录真实粗体，需核对系统返回字面、引擎注册和传输预算。124 三端 Browser 通过，175～177 三端 Native 仍在导出、键盘焦点或译文控件定位失败。040/069 在 macOS 的独立读回发现文本没有完全替换。054/060 在 macOS 的系统另存取消后焦点失败，112、119、125 和 186 也待修复。[Windows 181](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16052203558) · [Windows 182](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16053756045) · [全部失败步骤](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16054062892)
- `TC-CALC-003`、`TC-FILE-OPEN-041` 和 `TC-NP-109` 在适用平台通过。`TC-EXPLORER-013`、`TC-FILE-OPEN-006` 在 macOS Native 仍额外读到 `Total 14`。052 的 macOS 通过，Linux 停在归档提取进度等待。[macOS 串扰回执](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16055350280) · [Linux 052](https://github.com/engcapa/taomni/actions/runs/47796553423/artifacts/16053511703)

### Word 批次 A、PDF 表单与当前回执

- 070、071、101、103、104、111、113、114、139、140、149、150 已迁至 WordCraft。修复 YAML 引号和验收步骤映射，按固定源码 `5d658dc0` 使用 `document.layout`，并核对 `uiInspect()`、`docInspect()` 和 F10、Q 的命令 ID 匹配代码。文本框用例独立读回保存件，检查锚点、尺寸、原件及其它内容。[Word 步骤](../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/steps/wordcraft.py)
- 47812195313 已结束，绑定 `f88814ae0`，选集 SHA-256 为 `643f8146c1a7e55925477e6e4ae57df8022b8e5b450c93f441b2245618916997`。21 个分片完成，汇总有 186 条失败记录、0 跳过。101 三端 Browser 通过。F10、Q 的命令 ID 检索、创建批注和中文组词已执行。070 的正文文本框超出初始可见范围，Linux 和 macOS 的 071 也停在首次定位文本框，103 的逐字输入生成多条修订，111 和 112 的替换框焦点、113/114 的段落样式、139/140 的分节定位或页脚、149/150 的阅读模式或页脚仍失败。Linux Native 104 的截图显示 Track Changes 开启，最后一次粘贴时状态栏提示剪贴板为空，DOCX 缺少预期的 `w:ins`。[选集](https://github.com/engcapa/taomni/actions/runs/47812195313/artifacts/16056980414) · [汇总](https://github.com/engcapa/taomni/actions/runs/47812195313/artifacts/16060772831) · [Linux Native 104](https://github.com/engcapa/taomni/actions/runs/47812195313/artifacts/16060815287)
- `4ad74a37a` 让 Word 查找对话框处理 Enter 时保留输入框焦点，111 和 112 核对从 Find Next 经 Tab 进入替换框，对应 UI-INP-06、UI-FOC-02、UI-KEY-02、UI-PAT-05 和 EXC-CRAFT-CANVAS。070 先适配整页再按实际页宽换算点击，103 用单次组词提交检查一条插入修订。固定源码 WASM 编译、补丁重新应用、16 项 QA 单测、9 项 Browser 和 9 项 Native dry-run、`audit --gate`、`pnpm check:refactor` 通过。47823206533 绑定该提交，包含 Word 批次 A、112、Calc 与 Explorer、`ui-contract` 和完整 `crash-regression`。选集已生成，检查点时尚无完成分片。[Word 修复](https://github.com/engcapa/taomni/commit/4ad74a37ad293f61ae16c5e0b8571ac403079536) · [三端复验](https://github.com/engcapa/taomni/actions/runs/47823206533) · [选集](https://github.com/engcapa/taomni/actions/runs/47823206533/artifacts/16061303091)
- `94829d561` 将测试文本保留在隔离 runner 的剪贴板供 WebView 异步读取。104 新增保存前的修订文本断言，并保留独立 OOXML 读回。071 适配整页后编辑和重开文本框，113/114 从文档开头定位目标段落，139/140 通过查找选中第二分节的待替换句子，149/150 显式聚焦阅读画布再按 Escape，150 适配整页后读取附录页脚。31 项工具单测、3 项 Browser 和 18 项 Native dry-run 及静态门禁通过。47826815481 已生成选集，覆盖 18 个系统粘贴用例、Word 批次 A、PDF 表单、Calc 与 Explorer、`ui-contract` 和完整 `crash-regression`，检查点时尚无完成分片。[QA 修复](https://github.com/engcapa/taomni/commit/94829d56182c31371dddb5046ea0dec9f6467c2a) · [三端复验](https://github.com/engcapa/taomni/actions/runs/47826815481) · [选集](https://github.com/engcapa/taomni/actions/runs/47826815481/artifacts/16063291568)
- `8e3cbd1e7` 在独立系统剪贴板验证后丢弃 `TC-CALC-003` 的临时 Notepad 文档。三个关联用例的 dry-run 和静态门禁通过。复验时检查 `TC-EXPLORER-013`、`TC-FILE-OPEN-006` 的 macOS 回执是否仍混入 `Total 14`。[Calc 用例](https://github.com/engcapa/taomni/commit/8e3cbd1e7) · [三端复验](https://github.com/engcapa/taomni/actions/runs/47823206533)
- 47815413331 绑定 `2f0b0af37`，已结束，选集 SHA-256 为 `10a8a922291ea48b51466c3b6f2fa0b4dd9119f14fbaa5af87ec0a9f83eb52cc`，汇总有 108 条失败记录、0 跳过。Windows 074 全流程通过。Linux 065/074/092 停在带色字段 `Rowan` 的 OCR 定位。macOS 074 保存件读回 `RowProtected contactan`，065 停在再次定位修改后的字段，macOS 和 Windows 092 停在恢复后字段读回。034、119、177 在三端仍有失败。Linux Native 分片 3 回执为 `receipt-run-20261207-123233-247038616`，二进制 SHA-256 为 `73ca85b5f3fa28d69a0da778a72821b41509cd77db661b9e30461536565a0ef6`，074 用例摘要为 `fd9a946aa7666b55719cb3ba8586c7caa3e521b473809311b66a2f7edf90cd2d`。[选集](https://github.com/engcapa/taomni/actions/runs/47815413331/artifacts/16058051981) · [汇总](https://github.com/engcapa/taomni/actions/runs/47815413331/artifacts/16060319231) · [Linux 原始分片](https://github.com/engcapa/taomni/actions/runs/47815413331/artifacts/16061763269) · [Windows 原始分片](https://github.com/engcapa/taomni/actions/runs/47815413331/artifacts/16061846431) · [macOS 原始分片](https://github.com/engcapa/taomni/actions/runs/47815413331/artifacts/16061898997)
- `3bab0df70` 修复共享 Craft 的 macOS Edit 菜单转发。在聚焦的文字输入或画布上，⌘A、⌘Z、⌘⇧Z 发送成对按键，补齐 egui 隐藏输入框用来识别键盘事件的 `keyCode`，对应 UI-KEY-02、UI-FOC-02 和 EXC-CRAFT-CANVAS。074 保留真实 ⌘A、系统粘贴、原路径保存和独立 PDF 读回，并留存选区截图。070 核对选中整个文本框文字。OCR 点击在整帧稀疏识别失败后增加自动分割，回放三端旧截图均定位到 `Rowan`。37 项 Vitest、31 项 QA 单测、9 项 Native 与 3 项 Browser dry-run、QA 审查、Cargo 版本元数据和 `check:refactor` 通过。实际 AppKit、WKWebView 焦点和组词期间的快捷键、四个签名模块及三端内容读回待验。[共享快捷键修复](https://github.com/engcapa/taomni/commit/3bab0df70369ccc4b3eba81e24a2f3c17f808305)

### 待办（按序）

1. 收取 47823206533 和 47826815481 的分片并对照上述源码 SHA。复查 070/071、103/104、111/112、113/114、139/140、149/150，以及 `TC-CALC-003`、`TC-EXPLORER-013`、`TC-FILE-OPEN-006` 的 macOS 案例串扰。检查失败分片的截图、实际动作和保存件读回。按选集记录源码、runner 镜像、构建与签名包身份、用例摘要、回执和原始资产。
2. 发起 `3bab0df70` 的三端 `qa-ui-auto-platforms.yml`，选 `scope=selected`、`modes=browser,native` 与 `native_release=true`。覆盖四个 Craft 模块的编辑快捷键、PDF 065/074/092、Word 070/071/112/119、Excel 176、PPT 040/069/177、`ui-contract` 与完整 `crash-regression`。验收 macOS 074 的 Contact 精确等于 `Protected contact`，仍是 AES-128、同一受限用户密码与权限。接续 065 的二次提交及外部写冲突、092 的 Vault 恢复与同路径读回。复核 macOS 真按键、AppKit 菜单动作、编辑框与画布焦点、组词及一次触发一次操作。继续排查 034 批注定位、119 缩放控件、177 中文功能区和 Windows 181/182 粗体字面。
3. 继续批次 B Excel（072/073、093/094、097/098、105/106、`TC-UIC-DLG-excel-find-*`）、批次 C PPT（039、075～078、081～088、095/096、141/142、`TC-UIC-DLG-ppt-*`）、批次 D PDF（079/080、091、099/100、145、147、`TC-UIC-DLG-pdf-*`）。UI 契约注册表中指向旧 DOM 对话框的项随迁移更新，用 `ui_contract_gen` 重新生成。确有退役的选择器再用 `--update-baseline` 更新 `coverage-baseline.json`。
4. P3-1 在全部旧用例迁移并通过后，审计 DOC/RTF/ODT、XLS/XLSM、PPT/ODP 及 Excel 兼容读取等消费方。移除四个模块中遗留的旧 UI、依赖和监听，清理 `feature-list.md` 与 testid 目录。
5. 在 GitHub runner 上用同样本测 p50/p95。049/050 测 Excel 兼容大表打开、并行、远程视口滚动和关闭后会话清理，181/182 测 Word、PPT 冷、热字体预取，178 对照 v2 V-05 指标。将数据和原始资产写入本文档。
6. 在**同一最终候选 SHA** 上跑三端 Browser 和签名 Native，macOS 覆盖 ARM64 与 Intel。选集 `tags=taoffice,ui-contract,crash-regression`，附加 `case_ids=TC-NP-108,TC-NP-109,TC-NP-110,TC-FILE-OPEN-008`。用 `qa-release-candidate.yml` 验证安装、升级、回退、备份恢复及签名，用 `qa-modular-gates.yml` 收齐 G1～G11，每项绑定 SHA、runner 镜像、包摘要与原始资产。
7. 使用有授权的 WPS、Microsoft 365、Microsoft Project、Visio 验证原应用兼容性并留证据。门槛全部通过后再按模块独立发布流程签收与发布。

### 约束与经验

- 本地做单测、契约、静态、格式、依赖边界与构建检查。Browser、Native、安装和签名验收走 GitHub。按分片核对原始回执后及时清理下载副本与构建临时产物。
- CI 的 `cargo fmt` 覆盖所有非 vendor 工作区 crate，务必 `-p` 列全所有改动 crate。重生成 Craft 补丁必须 `git apply --index`，提交前看 `git diff --stat`。`craftFrame.js` 在沙盒中不含 `documentFonts.js`，不得相互 import。
- 用已登录的 `gh` 调度 `qa-ui-auto-platforms.yml`，带 `case_ids` 时传 `scope=selected`。

## 历史接手摘要 · 2026-12-07 早

从 `feat/taoffice-craft-embed` 的最新交接提交接手。最近的产品源码是 `aea20265e0453a86cca0dde499135a0cd833f84f`，最新的 Browser 用例修订是 `70795989d4f4b302fddcf26748d7f48db2ae24b6`。Word、Excel、PPT、PDF、Visio、Project 当前版本依次为 **0.6.42、0.4.56、0.3.51、0.3.35、0.4.9、0.6.7**。生产发布仍需最终候选的同源三端回执、原应用兼容性验证，以及签名包的安装、升级、回退和 G1～G11 回执。[GitHub 分支](https://github.com/engcapa/taomni/tree/feat/taoffice-craft-embed) · [产品源码](https://github.com/engcapa/taomni/commit/aea20265e0453a86cca0dde499135a0cd833f84f) · [用例修订](https://github.com/engcapa/taomni/commit/70795989d4f4b302fddcf26748d7f48db2ae24b6)

### 已提交的产品改动

- Word 修复同一输入帧中 F10 与后续按键的处理顺序。27 项键提示单测和 WASM 编译检查通过。118 已在三端 Browser 通过。119 仍需签名桌面跑通横向连续节、撤销重做和 DOCX 读回。[Word 修复](https://github.com/engcapa/taomni/commit/13c50278d16b90a55af3226ba0505eaa8c2061b6) · [118 三端验收](https://github.com/engcapa/taomni/actions/runs/47694094882)
- Word 和 PPT 按字族与样式读取系统字体，在 WASM 初始化时并行发出首批最多四项请求。9 项启动与字体单测通过。181/182 的真实粗体、缺失提示、签名包与首开延迟需从 Linux、Windows 回执和配对测量签收。[字体预取](https://github.com/engcapa/taomni/commit/aea20265e0453a86cca0dde499135a0cd833f84f)
- PDF 以工作区标签管理密码提示。0.3.35 接入核心原路径提交、修订回执和冲突处理，显式另存保留原件编辑。用例 065/074/092 已迁至实际画布。TypeScript、15 项前端单测、3 项 Rust 租约单测、9 项读回工具单测与 WASM 编译检查通过。AES-128、受限用户密码、权限位、原件和草稿恢复等待签名桌面独立读回。[PDF 提交](https://github.com/engcapa/taomni/commit/6c1591e19692dee93d304df9cf0a01af8d402c7f) · [桌面契约](taomni-modular-frontend-contract.md)
- Word、Excel、PPT、PDF 已接入自动草稿和关闭时保留或丢弃。原路径保存按文档修订确认，关闭冲突可回到原标签。旧基线的 062、184、185 已在三端通过原路径冲突与独立读回。最终候选仍需验证连续输入、强制退出、重启恢复和保存后清理。[恢复设计](taoffice-redesign-v2.md#43-原路径保存与本地恢复) · [旧基线回执](#完整基线的-native-回执)
- Excel 兼容阅读已按工作簿隔离后台解码并缓存活动表，原生检查点保留公式和工作表状态。Visio 已接入动态语言、保存冲突处理和连线标签坐标修复。Project 0.6.7 已按转换目标区分 MPX 导入的 512 MiB MSPDI 上限和 MPP 导出的 32 MiB 上限，并保有本地 MPPX 原路径保存、版本和草稿。对应的大文件、重开和原应用结果仍需复验。[Project 转换](https://github.com/engcapa/taomni/commit/45847a78e30dd92b57935726be65715e6d229e3d) · [Excel 兼容用例](../qa-ui-auto-tests/cases/TC-TAOFFICE-050-excel-legacy-native.testcase.yaml) · [评审进展](#实现与回执记录)

### GitHub 验收快照

| 源码 SHA | 已核验的结果 | 接手时查看 |
| --- | --- | --- |
| `aea20265e` | 已核验 9 个 Browser 分片。Linux 100/34、Windows 99/35、macOS 97/37 为通过/失败，均 0 跳过。027、055、118、128、189 三端通过，033、061、068、187 三端失败。 | 收取三端 Native，优先 028/056、065/074/092、119、181/182、178/188。Browser 失败用 `70795989d` 的修订结果接续。[三端验收](https://github.com/engcapa/taomni/actions/runs/47695607551) · [选集](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16007636257) |
| `70795989d` | 三端 Browser 专项选集已生成，覆盖修订后的 033、061、068、128、187 和完整 `crash-regression`，执行回执待收。 | 核对新步骤和业务读回，优先排查 033 便签的间歇提交失败及 187 实际插页位置。[Browser 专项](https://github.com/engcapa/taomni/actions/runs/47697944432) · [选集](https://github.com/engcapa/taomni/actions/runs/47697944432/artifacts/16008602925) |
| `6c1591e19` | 已核验 9 个 Browser 分片。Linux 97/35、Windows 98/34、macOS 97/35 为通过/失败，均 0 跳过。118、128、PDF 密码对话框三端通过。 | 收取 PDF 0.3.35 与 Word 0.6.41 的签名桌面回执。[三端验收](https://github.com/engcapa/taomni/actions/runs/47694094882) · [选集](https://github.com/engcapa/taomni/actions/runs/47694094882/artifacts/16007110169) |
| `45847a78e` | 027 和 055 在三端 Browser 通过。Project 三目标签名任务通过，六个 Native 分片正在执行。 | 优先查 028 退出重启与 056 新大 MPX 的后段任务、原件摘要和读回结果。[Project 专项](https://github.com/engcapa/taomni/actions/runs/47669254639) · [选集](https://github.com/engcapa/taomni/actions/runs/47669254639/artifacts/15997083820) |
| `acae29dfc` | 已核验旧完整基线的 9 个 Browser 与 9 个 Native 分片。062、180、184、185 三端 Native 通过。119、090、177、034 三端失败。 | 按下方平台分片对照失败步骤，并用新候选复跑。[完整基线](https://github.com/engcapa/taomni/actions/runs/47663872745) · [Native 分片](#完整基线的-native-回执) |

### 上生产的接续顺序

1. **先核验数据安全和原生输入。** 收取 065/074/092，对比两次原路径保存、外部修改、冲突后的草稿、错误密码、AES-128 和权限位。收取 119、090、178/188 与 Project 028/056，核对真实快捷键、撤销、退出重启、Vault 恢复和大 MPX。旧基线 034/090/177 遇到 OCR TSV 的 `KeyError: 'level'`。先看对应原始资产辨明 OCR 工具故障与产品失败，再复跑受影响用例。[Native 分片](#完整基线的-native-回执)
2. **修复当前失败并完成评审余项。** 先用最新 Browser 专项收口 033、061、068、187，继续迁移仍引用旧控件的用例，保留真实输入与文件读回。随后按评审补齐 Excel/PDF 字体回退、DeckCraft 剩余译文、Craft 菜单关闭和切换文档、Project 大文件二进制传输。为 Excel 兼容大表和 Word/PPT 首开用同样本复测 p50/p95。用独立提交和用例记录每项实际结果。[历史失败清单](taoffice-research/craft-hosted-regressions-2026-12-05.md) · [逐项待办](#上生产待办)
3. **以最终候选 SHA 跑完整验收。** 用签名 QA 核心及模块覆盖 Linux、Windows、macOS 的 Browser 和 Native，纳入 TaOffice、相关 Notepad/文件打开、`ui-contract` 和完整 `crash-regression`。补发版声明中的 macOS Intel 等目标。核对用例、选集、runner、构建和包摘要，再用 WPS、Microsoft 365、Project 和 Visio 等适用原应用打开、编辑、复存同一批实物，与 v2 的 AC/V 条目逐项对应。[验证手册](../qa-ui-auto-tests/ci/README.md) · [v2 验收](taoffice-redesign-v2.md#8-验收和证据)
4. **用同一 SHA 走发布验收。** 生成各目标的签名候选，验证安装、升级、回退和数据恢复，逐项收齐 G1～G11 原始回执。所有引用包和签名资产通过核验后，再按变更归属发布 `modules.json` 和 `latest.json`。[Release Bundle](../.github/workflows/release.yml) · [签名候选](../.github/workflows/qa-release-candidate.yml) · [G1～G11](../.github/workflows/qa-modular-gates.yml)

## 实现与回执记录

当前验收候选为 `aea20265e0453a86cca0dde499135a0cd833f84f`，Word 0.6.42、PPT 0.3.51 在 WASM 初始化时发起首批最多四项系统字体读取，等引擎就绪后注册，再打开文档。仍按实际字族、样式和字节预算处理字体，保留缺失提示。启动顺序与字体读取的 9 项单测、QA 契约和静态门禁通过。三端选入 Word 118/119、字体 181/182、加密 PDF 065/074/092、草稿与页面操作 178/187/188、Project 027/028/055/056、相关 Office 用例、`ui-contract` 和完整 `crash-regression`。已核对 21 个分片的选集，摘要为 `214810f300737d2fc47d31a14bbacade3f11fd58cdd63e777e8a64038bb93757`。181/182 在 Linux 和 Windows 验证启动期请求、已注册粗体与缺失对照，真实首开耗时和签名回执待收。[字体启动修复](https://github.com/engcapa/taomni/commit/aea20265e0453a86cca0dde499135a0cd833f84f) · [当前三端验收](https://github.com/engcapa/taomni/actions/runs/47695607551) · [选集](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16007636257)

`aea20265e` 的 9 个 Browser 分片已核对回执、汇总和选集内的用例摘要，源码标识为 `95bf3398958b1bd82ce78b11ea28709ccd1c7570c29abd16e9a2088445beaf0a`。Excel 089 在 Linux、Windows 通过，macOS 在第 30 步草稿预览的焦点断言失败。下表按分片 1～3 链接原始回执和汇总。

| Browser runner | 通过 / 失败 / 跳过 | 原始分片回执 |
| --- | --- | --- |
| ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | 100 / 34 / 0 | [215914-352563531](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011739171) · [214710-083181433](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011907405) · [215335-508145339](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011615694) |
| windows-2025 X64 | 99 / 35 / 0 | [214703-813626400](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16012697771) · [220406-182749500](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011913734) · [220843-461107700](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011728544) |
| macos-15 / macos15 20261130.0572.1 ARM64 | 97 / 37 / 0 | [220032-987726000](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16012396889) · [215548-437328000](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16011438396) · [213234-145686000](https://github.com/engcapa/taomni/actions/runs/47695607551/artifacts/16010711744) |

Word 0.6.41 的旧逻辑回归单测在 F10 与字母同帧时停在 Home，修订后进入 Layout 并消费字母输入。Browser 118 增补了发送 F10 前的画布焦点断言。源码 `6c1591e19692dee93d304df9cf0a01af8d402c7f` 上三端通过，118 用例摘要为 `567ad54a9ea58800772d47277044c81690a6a58cb525b10d640e155b60b5c9fa`。Linux、Windows、macOS 回执依次为 `receipt-run-20261206-210446-686970573`、`receipt-run-20261206-205746-700335500`、`receipt-run-20261206-210816-031227000`。119 等待签名桌面回执。[Word 修复](https://github.com/engcapa/taomni/commit/13c50278d16b90a55af3226ba0505eaa8c2061b6) · [Linux 分片](https://github.com/engcapa/taomni/actions/runs/47694094882/artifacts/16009693039) · [Windows 分片](https://github.com/engcapa/taomni/actions/runs/47694094882/artifacts/16009043983) · [macOS 分片](https://github.com/engcapa/taomni/actions/runs/47694094882/artifacts/16009823132)

PDF 0.3.35 通过核心文档租约写回本地原路径，按文档、请求和修订确认落盘。加密表单保留原密码与权限。显式另存仍保留原件修改，外部写入冲突交给共享对话框。065/074/092 改用实际画布，检查两次原路径保存、外部写入冲突、AES-128 与权限、Vault 锁定和恢复后的表单值。034/178 验证副本与源文件，187/188 验证浏览器下载和签名桌面原路径恢复。TypeScript、15 项前端单测、3 项核心 Rust 租约单测、9 项独立读回工具单测、PdfCraft WASM 编译检查、QA 契约和静态门禁通过。早一版 PDF 0.3.34 已通过生产 Vite 构建。当前版本的签名包和桌面结果待收。[PDF 保存提交](https://github.com/engcapa/taomni/commit/6c1591e19692dee93d304df9cf0a01af8d402c7f)

`6c1591e19` 选入 033、034、065、074、092、118、119、128、178、187、188、`ui-contract` 和完整 `crash-regression`。选集摘要为 `6a5988eda0c016e8bbdb7156f93af54e547f6bd272532a23886a8db90110f75a`，各平台 3 个 Browser、4 个 Native。签名桌面优先核对 065/074/092 的独立读回、119 的原生输入与 Word 布局，以及 178/188 的未保存状态和原路径结果。[三端验收](https://github.com/engcapa/taomni/actions/runs/47694094882) · [选集](https://github.com/engcapa/taomni/actions/runs/47694094882/artifacts/16007110169)

在 `feat/taoffice-craft-embed` 接续。此前产品提交 `b4f7628630b474c03175c1f094977f7a340ec1a9` 的 Word、Excel、PPT、PDF、Visio、Project 版本依次为 **0.6.40、0.4.56、0.3.50、0.3.34、0.4.9、0.6.7**。PDF 以独立的工作区标签接收加密打开结果。需要密码时从宿主显示焦点受控的对话框，错误密码可重试，Esc 返回输入密码按钮，锁定标签允许切回其它文档。确认正确密码后才显示对应文档画布。固定 PdfCraft WASM 编译检查、生产 Vite 构建、11 项前端单测、QA 契约和静态门禁通过。三端运行包含两项密码用例、033、034、178、187、188、`ui-contract` 和完整 `crash-regression`。已核对 21 个分片的选集，摘要为 `ec007410ddf78c1d127832e2e05af621aa7bafd185a1c255e2b1bf215f07a304`。065/074/092 的原路径写回与恢复已在后续候选接入，桌面回执待收。[PDF 修复](https://github.com/engcapa/taomni/commit/b4f7628630b474c03175c1f094977f7a340ec1a9) · [三端专项](https://github.com/engcapa/taomni/actions/runs/47687256014) · [选集](https://github.com/engcapa/taomni/actions/runs/47687256014/artifacts/16004040711)

PDF 0.3.34 的密码对话框在三端 Browser 通过，用例摘要为 `05774dc7e16d08f44aacc7c44f3428d1c6781f7788be32d7c9919916c59f3f0b`。Linux Ubuntu 24.04 X64、Windows Server 2025 X64、macOS 15 ARM64 的回执分别为 `receipt-run-20261206-194539-532364325`、`receipt-run-20261206-195117-793829400`、`receipt-run-20261206-194249-779586000`。该运行的 9 个 Browser 分片已核验，Linux 95/37、Windows 95/37、macOS 94/38 为通过/失败，均 0 跳过。签名桌面回执待收。[Linux 分片](https://github.com/engcapa/taomni/actions/runs/47687256014/artifacts/16006333166) · [Windows 分片](https://github.com/engcapa/taomni/actions/runs/47687256014/artifacts/16007780834) · [macOS 分片](https://github.com/engcapa/taomni/actions/runs/47687256014/artifacts/16006642411)

模板 128 在三端通过，源码为 `07cef1fcf113f927d7553f8affed8cebc7fc55ce`，用例摘要为 `b85f0e48ba497f6217220d00d98ddfceb51b764ac66292fd13366970c1e3292e`，选集摘要为 `9bccaefd4206375345754d8b8d818274e159aa37dc3030887b6f020e56a13074`。Linux、Windows、macOS 的回执分别为 `receipt-run-20261206-200418-295108911`、`receipt-run-20261206-200607-946766500`、`receipt-run-20261206-200345-314121000`。对应平台为 Ubuntu 24.04 X64、Windows Server 2025 X64、macOS 15 ARM64。[Linux 分片](https://github.com/engcapa/taomni/actions/runs/47688812316/artifacts/16007925480) · [Windows 分片](https://github.com/engcapa/taomni/actions/runs/47688812316/artifacts/16007682367) · [macOS 分片](https://github.com/engcapa/taomni/actions/runs/47688812316/artifacts/16007755478)

最新 Browser 专项绑定 `70795989d4f4b302fddcf26748d7f48db2ae24b6`，覆盖 033、061、068、128、187 和完整 `crash-regression`。选集含 9 个分片，摘要为 `f925186834e57a2f55d9659a50910d2e6502bb901cd9b19229c8019e51e2d4b2`。061 在实际 WordCraft 画布用段落快捷键，保留数值断言、原路径和 OOXML 读回。068 的三端旧截图表明固定坐标会覆盖原有标题，修订版通过命令面板插入独立文本框并验证两段内容。033 检查页操作的实际目标，187 先用 Fit one full page 再用 Last page 后断言插页位置。Windows 033 在另一轮停在第二条便签提交，仍需复查新一轮结果。上一轮两用例专项在计划排队时请求取消，合并到本轮。受影响的 QA 契约、选集和静态检查通过。[旧 068 分片](https://github.com/engcapa/taomni/actions/runs/47687256014/artifacts/16007500550) · [合并后的三端 Browser 专项](https://github.com/engcapa/taomni/actions/runs/47697944432) · [选集](https://github.com/engcapa/taomni/actions/runs/47697944432/artifacts/16008602925)

Word 与 PPT 按文档中的格式请求系统常规、粗体、斜体和粗斜体。系统字体集合返回匹配的单字面，缓存按字族与样式区分。缺少匹配样式时由引擎回退。固定源码的两项 WASM 编译检查、16 项前端单测、3 项字体读取检查、Windows 目标类型检查和 QA 契约通过。181/182 在 Linux、Windows 核对签名引擎注册真实粗体及缺失对照字体。三端专项还包含 053/054、059/060、118/119、175、177、`ui-contract` 和完整 `crash-regression`。[字体提交](https://github.com/engcapa/taomni/commit/ba8fe5678224e68b2401610a5a3406bae8a3b496) · [三端专项](https://github.com/engcapa/taomni/actions/runs/47676507449)

Project 0.6.7 专项绑定 `45847a78e30dd92b57935726be65715e6d229e3d`，覆盖 027、028、055、056、`ui-contract` 和完整 `crash-regression`。选集共 12 个分片，三端 Browser 各 133 项，Linux、Windows Native 各 136 项，macOS Native 135 项。选集摘要为 `bc29640bd9e01efc298ef2edb98df494db7c31187a2859ddd87102e1c9d3c0fa`。三端 Browser 的 027 和 055 通过，用例摘要分别为 `712352692c0b3637289fd24232d218384635a094b42b24095dae0db1750154b9`、`b291df57eb7decc0e72dd1f0101d7f93a8d9d840467442f5a3024fc6c6f82cee`。签名构建和 028/056 的桌面结果待收。[Project 三端验收](https://github.com/engcapa/taomni/actions/runs/47669254639) · [选集](https://github.com/engcapa/taomni/actions/runs/47669254639/artifacts/15997083820)

| Project Browser 分片 1 | Runner | 通过 / 失败 / 跳过 | 回执 | 原始资产 |
| --- | --- | --- | --- | --- |
| Linux | ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | 95 / 37 / 0 | `receipt-run-20261206-172051-880938891` | [分片](https://github.com/engcapa/taomni/actions/runs/47669254639/artifacts/16000394718) |
| Windows | windows-2025 X64 | 94 / 38 / 0 | `receipt-run-20261206-172818-125059300` | [分片](https://github.com/engcapa/taomni/actions/runs/47669254639/artifacts/16002302044) |
| macOS | macos-15 / macos15 20261130.0572.1 ARM64 | 95 / 37 / 0 | `receipt-run-20261206-172540-695731000` | [分片](https://github.com/engcapa/taomni/actions/runs/47669254639/artifacts/16001482901) |

完整三端验收绑定 `acae29dfcaf7ed96fa862b9d95d642e1c19dd03b`，包含 Project 0.6.6、Word 119 的 macOS F10 修订、TaOffice、关联 Notepad 和文件打开、`ui-contract` 与完整 `crash-regression`。三端 Release QA 核心已构建。18 个分片覆盖三端 Browser 各 162 项，Linux 和 Windows Native 各 189 项，macOS Native 186 项。选集摘要为 `b9f17c7cce3ac8b70daab383da71968f2cd0da23de0d98642487555922ade1c2`，源码身份为 `2fb878a449afd97cde13a4369f72767818e94827d1a92a7f4648d057e6e9c3b2`。Linux、macOS 的 Browser 分片 3 均核验 `TC-FILE-OPEN-008` 通过，用例摘要为 `2da0b275cd0c68c64d548737c1edfcdc9ef49748716da0bad661405f0f37b60a`。发布验收需要包含 Project 0.6.7、字体和后续用例修订的最终源码回执。[完整三端验收](https://github.com/engcapa/taomni/actions/runs/47663872745) · [选集](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15996723543)

| Browser 分片 3 | Runner | 回执 | 原始资产 |
| --- | --- | --- | --- |
| Linux | ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | `receipt-run-20261206-165820-695456757` | [分片](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15998718127) |
| macOS | macos-15 / macos15 20261130.0572.1 ARM64 | `receipt-run-20261206-165743-011270000` | [分片](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15998982712) |

完整基线的 9 个 Browser 分片均已核验。Linux 110 通过、52 失败，Windows 111 通过、51 失败，macOS 107 通过、55 失败，均 0 跳过。Excel 089 在三端通过。128 在 Linux 和 macOS 停在 PDF 模板的共享画布定位，Windows 停在预览重载。118 在 Linux、Windows 通过，macOS 停在布局功能区选择。118、128 后来在较新候选均取得三端 Browser 通过回执。[Linux 089/128](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15999709205) · [Windows 089/128](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15999819988) · [macOS 089/128](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16000331024) · [macOS 118](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15999282244)

### 完整基线的 Native 回执

以下 9 片绑定 `acae29dfcaf7ed96fa862b9d95d642e1c19dd03b`，选集摘要 `b9f17c7cce3ac8b70daab383da71968f2cd0da23de0d98642487555922ade1c2`，QA 核心标识为 `com.taomni.app.qa`。每行按分片 1～3 列出回执，原始资产内可复核签名模块身份、用例摘要和失败步骤。[运行](https://github.com/engcapa/taomni/actions/runs/47663872745) · [选集](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/15996723543)

| Runner | 通过 / 失败 / 跳过 | QA 核心 SHA-256 | 原始分片回执 |
| --- | --- | --- | --- |
| ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | 118 / 71 / 0 | `0c75aaded9e4d817b3e2484031eb516fb61e190817dab132ee7394b7c773ab9f` | [212033-062293965](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16012620558) · [212243-641319069](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011572830) · [211715-738932119](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011730753) |
| windows-2025 X64 | 116 / 73 / 0 | `0d5bfc874da8ab28ca8bc97e151bb4ab1c0c3c79f248862a4a979a3b4d9f1395` | [211418-658183300](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16012125546) · [211630-903663600](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011842004) · [211441-207356400](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011153740) |
| macos-15 / macos15 20261130.0572.1 ARM64 | 106 / 80 / 0 | `923f396b7f0eb2fc565fcf4591adaedf1bdd1af3d5a22f4d6795715d53477d13` | [212456-087671000](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011493418) · [212040-093533000](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011461440) · [212853-193822000](https://github.com/engcapa/taomni/actions/runs/47663872745/artifacts/16011103863) |

062、180、184、185 的三端通过用例摘要依次为 `b69e84ffa3e62577b69894c360150c5ea26e4680debc1ae869692fa0f7de3938`、`08a6f57a0d67ef6a2af55e263ebc915539fdfffd524565f1e0f46e8fb5a0657f`、`84e53500827e591d4190d240d28d95d9e2b44843479c933bc680774ce63034bb`、`051d92eea7f6820bdacef3f8095756ac536ca457e9c635da2b23d706ddd1d7bb`。Project 028 在 Linux、Windows 通过，macOS 的退出确认文案匹配失败。旧版 056 的普通样本三端通过，后续大样本仍待复验。

119 在初始页数 OCR 断言失败，尚未到达 F10 步骤。090、177、034 在 `click_craft_canvas_text` 报 `KeyError: 'level'`。178 在 Linux、Windows 停在插页目标，macOS 读回发现空白页插入到原有两页之间。188 在 Linux、Windows 同样停在插页目标，macOS 停在保留草稿后的编辑器关闭等待。这些分片的日志、截图和读回结果可用于复现。

此前 `2a817e197` 的完整验收与 `e24968ff1` 的三端专项在计划任务排队时取消，当前完整验收覆盖两轮选集并包含 macOS F10 发送修复。[此前完整验收](https://github.com/engcapa/taomni/actions/runs/47656004327) · [此前三端专项](https://github.com/engcapa/taomni/actions/runs/47661905643)

`ca1eba47e4222da95d6522a1f34d13c9cb39200e` 增加 PDF 批注和 macOS 画布输入专项，包含 033、034、090、119、176、178、184、185、`ui-contract` 和完整 `crash-regression`。033 已从旧 DOM 切到实际 PdfCraft，核对键盘提交、撤销、页序、旋转、关闭时下载副本及源文件摘要。旧旋转选择器的浅覆盖基线在 `F-FILEOPEN-1` 记录一项，074/092 的加密文档和权限断言待迁移。macOS 原生输入脚本从唯一可见画布取坐标，脚本契约核对隐藏标签与多个可见目标。8 个受影响用例的契约和静态门禁通过。已核对 12 个分片的选集，三端 Browser 各 131 项，Linux、Windows Native 各 135 项，macOS Native 134 项。选集摘要为 `c306c86e7b6d00e776ec4467851100b16fbee9909eeb9aff41f916d675e61e67`。[代码](https://github.com/engcapa/taomni/commit/ca1eba47e4222da95d6522a1f34d13c9cb39200e) · [三端专项](https://github.com/engcapa/taomni/actions/runs/47672328453) · [选集](https://github.com/engcapa/taomni/actions/runs/47672328453/artifacts/15999071750)

该专项的 Browser 033 三端均停在第二次激活便签工具。命令列表先高亮「Undo Add sticky note」，再列出「Sticky note」。用例已补方向键选择原命令并保留保存件的批注、页序、旋转和原件摘要。128 的 PDF 模板步骤改为等待当前文档对应共享画布。187 的浏览器插页步骤使用画布的 End 到文末，继续检查实际的末页目标。三个修订均待 GitHub 复跑。[用例修订](https://github.com/engcapa/taomni/commit/07cef1fcf113f927d7553f8affed8cebc7fc55ce) · [033 Linux](https://github.com/engcapa/taomni/actions/runs/47672328453/artifacts/16002655449) · [033 Windows](https://github.com/engcapa/taomni/actions/runs/47672328453/artifacts/16002556158) · [033 macOS](https://github.com/engcapa/taomni/actions/runs/47672328453/artifacts/16001828844)

WordCraft 0.6.39 修复连续节换纸后的打印分页。两节纸张相同继续同页，纸张尺寸变更时从新页排版，DOCX 保留原有连续分节类型。按 EXC-CRAFT-CANVAS、UI-FOC-02、UI-KEY-02、UI-PAT-15 和 UI-ZOOM-02 验收。118/119 已迁到实际画布，检查混合纸张、撤销重做、原路径保存和重开。118 覆盖浏览器中文组词，119 用签名模块覆盖缩放、中文粘贴与磁盘读回。固定源码上新分页用例先红后绿，布局单测修复前后均为 752 通过、3 失败、2 忽略，三个失败用例一致。WASM 编译检查、50 项 QA 工具单测、选集规划和静态门禁通过。三端执行待收。[118](../qa-ui-auto-tests/cases/TC-TAOFFICE-118-word-pagination-browser.testcase.yaml) · [119](../qa-ui-auto-tests/cases/TC-TAOFFICE-119-word-pagination-native.testcase.yaml)

119 的 macOS 输入脚本已补 F10 的物理键码 109。脚本模拟检查确认按 F10、P、O 的顺序发送，`pnpm check:refactor` 通过。签名桌面的功能提示、页面转为横向、撤销重做和 DOCX 读回以本轮回执为准。[输入修订](https://github.com/engcapa/taomni/commit/acae29dfcaf7ed96fa862b9d95d642e1c19dd03b)

Project 0.6.7 按转换目标应用上限，MPX 转成 MSPDI 可返回最多 512 MiB，MPP 导出上限为 32 MiB。056 动态生成一份笔记经 XML 转义后超过 32 MiB 的 MPX，打开后核对下游任务和原件摘要。8 项宿主单测、8 项前端单测、15 项发布流程契约、生产配置的前端编译和 055/056 用例契约通过。056 的大样本待签名桌面回执，二进制传输仍待开发。[修订](https://github.com/engcapa/taomni/commit/45847a78e30dd92b57935726be65715e6d229e3d) · [Native 056](../qa-ui-auto-tests/cases/TC-TAOFFICE-056-project-exchange-native.testcase.yaml)

`ed6597f498047318cf608fa868a4ce05bc3bcd78` 的 21 个分片均已按选集和回执校验。普通 MPX 的 Browser 055 与签名 Native 056 在三端通过。选集摘要为 `17959324e445bcbcae28c9e43761869625293926d0486fbcf8834c5dada2ad10`。055 用例摘要为 `0990d2543128b0618fcf887e2c0f4347d6c0d1d68160c88314b0ca3371d7ef1b`，056 为 `023c4bcba7c809ed7e4162720a6a814f85a2292a96bda31652f3274a07a8fe4e`。旧 Browser 033 三端均等待已退役的 PDF 页面选择器。旧 Native 034 的 Linux 通过，Windows 停在批注提交，macOS 的保存件未旋转和改页序。两项更新后的步骤等待 47672328453 的回执。[运行](https://github.com/engcapa/taomni/actions/runs/47596064435) · [选集](https://github.com/engcapa/taomni/actions/runs/47596064435/artifacts/15965788597)

| Project Native 056 | Runner | 回执 | 原始资产 |
| --- | --- | --- | --- |
| Linux | ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | `receipt-run-20261206-142851-366069132` | [分片 4](https://github.com/engcapa/taomni/actions/runs/47596064435/artifacts/15993617762) |
| Windows | windows-2025 X64 | `receipt-run-20261206-143106-608178300` | [分片 4](https://github.com/engcapa/taomni/actions/runs/47596064435/artifacts/15993932677) |
| macOS | macos-15 / macos15 20261130.0572.1 ARM64 | `receipt-run-20261206-143222-975305000` | [分片 4](https://github.com/engcapa/taomni/actions/runs/47596064435/artifacts/15992749212) |

`1e18d5986dd0866b2e1ced31610eb5aa0404700b` 的 9 个 Browser 分片均已核验。Linux 109 通过、53 失败，Windows 108 通过、54 失败，macOS 107 通过、55 失败，三端均为 0 跳过。059、189 和文件打开 008 三端通过。053 在 Linux、Windows 通过，macOS 的 053 和 Windows、macOS 的 067 跨版本复验由 0.6.38 候选接续。选集摘要为 `5f6a3a368e3a3d9cc4626c56fafade7107b20c569bd014b4a7040f31719a3836`，源码身份为 `5815431df77ee6fea228fa89f623d7a42e72cc5aaca219078112d4307c2c6e51`。三端 QA 核心构建通过，签名模块和 Native 用例待回执。[运行](https://github.com/engcapa/taomni/actions/runs/47621378788) · [选集](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15978511927)

| 059、189 的 Browser 分片 | Runner | 回执 | 原始资产 |
| --- | --- | --- | --- |
| Linux | ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | `receipt-run-20261206-124209-981664733` | [分片 1](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15988897447) |
| Windows | windows-2025 X64 | `receipt-run-20261206-124740-832051100` | [分片 1](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15989207503) |
| macOS | macos-15 / macos15 20261130.0572.1 ARM64 | `receipt-run-20261206-123940-615629000` | [分片 1](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15988648314) |

059 的用例摘要为 `93ff672c981c5ac158c4db253bd985e3e5a7a192a787d7db384d8ba75cf8a27e`，189 为 `b7b1f8004ea3ae47f0850230c126c216bca5e831d19654134518082b4eb5b9fa`。053 与 067 的原始步骤、执行结果及摘要见各平台的分片 2。[Linux](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15989576459) · [Windows](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15989818166) · [macOS](https://github.com/engcapa/taomni/actions/runs/47621378788/artifacts/15989028345)

`3e41622a2cfa4ad7eeaae0d670c87bf112964f50` 的 9 个 Browser 和 12 个 Native 分片已校验。三端 Browser 均为 104 通过、57 失败。Native 在 Linux 为 124 通过、64 失败，Windows 为 119 通过、69 失败，macOS 为 106 通过、79 失败，均为 0 跳过。180 在三个签名桌面运行通过，包含实际重启、欢迎页零 Office 加载及首次只加载 Word 的回执。选集摘要为 `717f84607ae41fa3ade50f21d3c6515dd76b73608231b2be9bc519a4a46bd484`，180 的用例摘要为 `08a6f57a0d67ef6a2af55e263ebc915539fdfffd524565f1e0f46e8fb5a0657f`。最终候选复跑待收。[运行](https://github.com/engcapa/taomni/actions/runs/47591086746) · [选集](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15962612802)

| Native 090/180 | Runner | 回执 | 原始资产 |
| --- | --- | --- | --- |
| Linux | ubuntu-24.04 / ubuntu24 20261129.29.1 X64 | `receipt-run-20261206-130313-103260944` | [分片 2](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15989829926) |
| Windows | windows-2025 X64 | `receipt-run-20261206-130210-023554600` | [分片 2](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990187470) |
| macOS | macos-15 / macos15 20261130.0572.1 ARM64 | `receipt-run-20261206-131346-992882000` | [分片 2](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990765840) |

同一 `3e41622a2` 候选的 176、178 在 Linux 和 Windows 通过。macOS 两项均在发出 ⌘Z 后仍显示修改，截图中 Excel 的单元格保留 `q`，PDF 仍有插入的空白页。故障采集时外层页面焦点位于 iframe。下一轮检查按键是否经过 AppKit Edit 菜单并交给画布，复验一次撤销和重做对应一次编辑。两个分片使用同一 Release QA 二进制，SHA-256 为 `0b62b95372eb7eb498acb52ed79a855e875ca714d2337341e2afbe10d008bf50`。176 在分片 2 的用例摘要为 `bdb63ce3d650d88b17cf5f99b2785d71be7d6c9fc0e1fc36675bc239b5512462`，178 在分片 4 的用例摘要为 `9b6755151d9002a8bcb835892dbf595e263353765fd554d06e6134692f8fc3ee`，分片 4 回执为 `receipt-run-20261206-130949-493915000`。[176 macOS](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990765840) · [178 macOS](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990391187)

旧 Native 090 在 Linux、Windows 重启恢复后，独立读回 B2=17、C2=34 及原公式，随后旧坐标进入 Open。macOS 停在画布未取得焦点。用例现从实际网格定位与编辑，通过可见 Info 和 Version history 标签进入版本还原。184/185 在 macOS 从只读磁盘版回到原标签时，改用指针聚焦实际画布再送出系统保存快捷键，继续校验外部原件和副本。062 的 Windows 保存件已读回，旧点击在表格的 `Pilot` 单元格写入 `Original saved`。用例现由文档起点进入第二段段尾，并保留对表格、页眉、页脚和关系的独立断言。这批用例修订已纳入 `e24968ff1` 三端专项。[062 Windows](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990307067) · [184 macOS](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15989962682) · [185 macOS](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15990391187)

上一完整候选 `cf9e630cd678c3887e4c60f962be30d627837586` 的计划任务生成 21 个分片。各平台有 162 项 Browser，Linux 和 Windows 各有 189 项 Native，macOS 有 186 项 Native。选集文件 SHA-256 为 `7c6a415cb8fb27ec268964aa75e3def369926507a010f68d20a295da13b8172d`。当前候选覆盖上述全部用例，旧运行在构建和执行任务仍排队时提交取消。[上一完整运行](https://github.com/engcapa/taomni/actions/runs/47625103643) · [选集](https://github.com/engcapa/taomni/actions/runs/47625103643/artifacts/15982875856)

评审 P0-1 的连续编辑保护。WordCraft、GridCraft、DeckCraft 及共享 PdfCraft 在空闲 1.5 秒或连续修改累计 5 秒时通过模块草稿租约尝试捕获最新修订。保存、丢弃及关闭会取消待执行的定时捕获。067 以连续按键检查输入结束时已出现自动草稿，并验证全部撤销后删除草稿。066 在签名桌面中比对留稿前后的标题，并独立读回保存的 DOCX 和原始备份。17 项前端单测、31 项 QA 工具单测、TypeScript、重构契约和 QA 目录检查通过。三端需要重跑同源草稿验收并补强制退出恢复证据。[Browser 067](../qa-ui-auto-tests/cases/TC-TAOFFICE-067-word-recovery-browser.testcase.yaml) · [Native 066](../qa-ui-auto-tests/cases/TC-TAOFFICE-066-word-recovery-native.testcase.yaml)

WordCraft 0.6.38 使用 WebView 的运行时平台选择画布方向键默认绑定。macOS 聚焦正文时，⌘←／⌘→ 移至行首／行尾，Option 加左右键按词移动。Windows 和 Linux 的 Ctrl 加左右键按词移动，Home 和 End 移至行首和行尾。UI-KEY-05、UI-KEY-07 对应的 053/054 和 066/067 通过真实按键进入追加编辑，再读取完整标题、原文件摘要及后续内容。旧 macOS 导出件中，新增文字插到了标题的 `notes` 前面。引擎单测核对两个平台的默认绑定、命令键位显示及用户自定义键位优先级。固定源码的 WASM 编译检查通过。三端签名回验待收齐。[macOS 旧回执](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982008960) · [Native 054](../qa-ui-auto-tests/cases/TC-TAOFFICE-054-word-legacy-native.testcase.yaml) · [Browser 067](../qa-ui-auto-tests/cases/TC-TAOFFICE-067-word-recovery-browser.testcase.yaml)

工具链候选 `893ccc8860ab70a0cccf6a10e56ef44c89313918` 的 9 个 Browser 分片已校验，共 324 通过、162 失败、0 跳过。复用统一工具链编译后，059、189 三端通过，053 在 Linux、Windows 通过。选集摘要为 `31dbda392794b9cb994a64af3a51618f779a1093e20883a1e01f23d2465ef3d2`。12 个 Native 分片待齐。更早的 `714b2bbdb` 各平台 Browser 失败为 54、56、58 项，多项停在旧渲染器选择器。[工具链候选](https://github.com/engcapa/taomni/actions/runs/47622325109) · [选集](https://github.com/engcapa/taomni/actions/runs/47622325109/artifacts/15978583490) · [上一轮运行](https://github.com/engcapa/taomni/actions/runs/47606709102)

旧候选的 Linux 089 在重载后直接显示正确的草稿恢复对话框。macOS 089 在输入后未产生编辑记录。新用例用 F2 进入 B2，以引擎当前编辑内容核对提交前的值，再从重新打开的对话框恢复。128 的 Linux 和 macOS 截图显示旧步骤右击到了文件行，新步骤从过滤后的空白区打开文件夹菜单并保留九种格式和重名断言。`3dd54eff34ed18f05ff43e2aec3164b12486cf59` 的三端 Browser 选集有 9 个分片，每平台 130 项，选集摘要为 `63237be24928a36aa9ffc8a652fd1d622a46f3059f2e466b70be716594adeba7`。三端分片 3 的文件打开 008 通过，其余六个分片在执行用例时取消，缺少有效执行回执。089 和 128 由完整三端运行继续验证。[089/128 专项](https://github.com/engcapa/taomni/actions/runs/47638698813) · [选集](https://github.com/engcapa/taomni/actions/runs/47638698813/artifacts/15987455556) · [Windows 取消记录](https://github.com/engcapa/taomni/actions/runs/47638698813/job/146123690238)

124 的 Linux 截图显示旧序列把 `w` 输入了正文。用例现通过 F10、W 打开 View 并断言文档仍为洁净，再关闭命令提示、进入阅读模式和用 Escape 退出。187 的三端旧运行均生成了按原顺序保留两页并在末尾添加空白页的副本。178、187、188 先用页面快捷键前往末页，再从 Edit 菜单插页。导出后独立核对原页序、末页尺寸及空白内容。三端旧导出件的独立读回、错误页序拒绝、28 项 QA 单测、重构契约和目录检查通过。新步骤待同源 Browser 和签名 Native 回执。[Linux 124](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982147148) · [macOS 124](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982615704) · [Linux 187](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982576784) · [Windows 187](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982943507) · [macOS 187](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982008960)

`2a817e197` 的完整运行同样包含 068、089、124、128、177、178、187、188、189。完整候选 `d457d3b98` 和专项候选 `384bd84e6` 均在计划任务排队时提交取消，验收由当前运行接续。[较早完整候选](https://github.com/engcapa/taomni/actions/runs/47645753631) · [较早专项](https://github.com/engcapa/taomni/actions/runs/47643889791)

189 的旧回执在三端都停于功能区坐标点击后的脏状态等待。新用例从缩略图面板的「+ New Slide」进入，并在新增、撤销、恢复后检查实际页数。保留草稿副本的 OOXML 读回和原件摘要。三端专项还包含 177，由 Native 验证功能区入口。[Linux 189](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982147148) · [Windows 189](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15983655024) · [macOS 189](https://github.com/engcapa/taomni/actions/runs/47606709102/artifacts/15982615704)

上一候选的 Visio、Project、共享草稿、Craft 和字体缓存专项单测已通过。核心文档提交的 10 项单测、Project 宿主的 6 项单测，以及 Project 与 Visio 的备份归属契约通过。Visio 与 Project 的生产前端构建、TypeScript、Rust 格式检查、重构契约及 QA 目录检查通过。

- DeckCraft 0.3.46。首行菜单、收起和展开按钮使用 DeckCraft 图标及本地化提示。UI-BTN-03、UI-MNU-05 和 UI-PNL-03 的验证覆盖点击图标、进入 File、Escape 回到同一文档及折叠后恢复功能区。缩略图选区的 Ctrl+D／⌘D 复用整页复制命令并选中副本。画布形状选区继续按同一快捷键复制形状。⌘⇧Z 与 Ctrl+Y 对应重做。版式、文本框、母版、放映和动画补齐 16 个简繁中文词条。068/069 核对版式、页序、备注、图表、文本框、撤销重做及保存重开。068 使用 Chromium 的组词会话，桌面系统 IME 待验。复制分派、egui 控件单测、固定源码 WASM 编译检查和独立 OOXML 读回通过，三端画布验收待回执。[Browser 068](../qa-ui-auto-tests/cases/TC-TAOFFICE-068-ppt-slide-structure-browser.testcase.yaml) · [Native 069](../qa-ui-auto-tests/cases/TC-TAOFFICE-069-ppt-slide-structure-native.testcase.yaml) · [Native 177](../qa-ui-auto-tests/cases/TC-TAOFFICE-177-deckcraft-native.testcase.yaml)
- 评审 P1-5。DeckCraft 0.3.49 补齐母版、放映、审阅和常用动画的简繁中文词条，功能区组标题和动画条目使用当前文档界面语言。Native 177 按 UI-A11Y-02 和 EXC-CRAFT-CANVAS 切换简体中文与英文，核对放映设置的实际按钮文字、当前文稿仍为已修改及随后保存的内容。简繁中文的放映设置与新建批注可访问名称通过 Rust UI 单测，固定 WASM 源码编译及静态门禁通过。新步骤待三端签名模块回验。[Native 177](../qa-ui-auto-tests/cases/TC-TAOFFICE-177-deckcraft-native.testcase.yaml)
- 评审 P1-5。Word、Excel、PPT 的 PDF 输出走独立副本保存。核心写盘前核验 PDF 文件信封，导出保留源文档修订和关闭保护。DeckCraft 主菜单已支持收起和展开功能区。175～177 从实际文件菜单导出，独立读取 PDF 内容流，核对原文件与草稿。177 还核对导出三页、原 PPTX 两页和原有媒体。固定 DeckCraft WASM 编译检查已通过，三个导出路径待同源桌面回验。
- 评审 P1-1。WordCraft 和 DeckCraft 启动时并发请求最多四个字体组，当前版本按字族与样式读取和缓存，给每个沙盒独立可转移的数据。181/182 核对首次及后续打开的安装字体、缺失对照字族和回退。TTC 样式已接入，冷开及重开增益还需同样本计时，Excel/PDF 回退仍待实现。[样式查询](https://github.com/engcapa/taomni/commit/ba8fe5678224e68b2401610a5a3406bae8a3b496) · [启动期预取](https://github.com/engcapa/taomni/commit/aea20265e0453a86cca0dde499135a0cd833f84f)
- 评审 P2-2。Project 0.6.6 对本地 `.mppx` 增加原路径保存与版本历史。核心沿用现有文档租约，校验 MSPDI XML 并保留写入前的版本。XML 和 MPX 沿用显式副本保存。原路径保存成功后确认草稿修订。另存后仍可继续保存原件。关闭时遇到写入冲突移交同一文档的冲突对话框。共享草稿保存分别等待原路径和副本的写入结果，Visio 0.4.9 随之更新。027/028 检查排程、保留和恢复草稿、原件与副本、关闭冲突及版本回退。028 增加保留草稿后完整退出和重启、重开原件恢复、原路径保存后清理草稿。备份契约同时检查 Project 和 Visio 的版本、草稿归属。Project 宿主 6 项和前端及共享流程 40 项单测已通过，使用生产配置完成 Project 与 Visio 前端编译。重启用例的三端回执、整库备份还原、原应用验证和二进制传输待完成。[Browser 027](../qa-ui-auto-tests/cases/TC-TAOFFICE-027-project-recalculate-browser.testcase.yaml) · [Native 028](../qa-ui-auto-tests/cases/TC-TAOFFICE-028-project-recalculate-native.testcase.yaml)
- 评审 P1-3。Visio 0.4.8 在保存或撤销后切换画布语言。重试会重新加载编辑器。原路径冲突可查看只读磁盘版本或保存副本，关闭时保存遇到冲突会把焦点交给当前文档的同一对话框。122/123 核对实际菜单、原件字节、副本和关闭保护。VSDX 导出已保留连接线标签的相对坐标，当前 Worker 每次解码使用独立 WASM 实例。
- 评审 P1-4。Excel 0.4.54 将 XLS、XLSB、ODS 的打开和视口解码交给各工作簿的后台任务，同时最多解码两份工作簿。XLS 和 ODS 缓存活动表的值和公式，估算上限为 64 MiB。RPC 用序号交付最新视口，关闭时取消会话。049/050 增加双标签、公式及远端视口检查。Excel 宿主 19 项、前端 34 项、SDK 27 项单测以及开发契约通过。三端签名运行和同样本延迟待回验。[Excel 提交](https://github.com/engcapa/taomni/commit/df904f316778bbd5c50aa07c86374fab1ef47b36)
- 评审 P0-2 的补充。Excel 0.4.55 依据 XLSX 包内的 VBA 项目和数字签名部件启用副本保存保护。176/186 用真实 VBA 样本保留原字节并以 XLSX 名称打开，核对副本提示、业务编辑的 XLSX 读回和原件摘要。保护策略与共享保存的 10 项 Vitest、Excel 宿主的 19 项单测和 QA 目录检查已通过。数字签名部件目前有单测覆盖，签名工作簿的原应用核验待完成。[Native 176](../qa-ui-auto-tests/cases/TC-TAOFFICE-176-gridcraft-native.testcase.yaml) · [Browser 186](../qa-ui-auto-tests/cases/TC-TAOFFICE-186-excel-protected-copy-browser.testcase.yaml)
- 评审 P2-1。空工作区保留主菜单、打开文件和标题，只读 Visio 也挂载工作区菜单。124 已从旧 Word DOM 迁到 WordCraft，覆盖 File、阅读模式、打开取消及第二份文档的标签归属。Craft 菜单的关闭文档和窗口切换仍待接入。
- 评审 P1-2。共享 PDF 启动失败后释放失败的 iframe、消息渠道和请求。重试可在工作区内重建运行时，各文档保留自己的标签。启动、切换、保存和运行错误各有对应操作。语言失败时保留画布，另存失败保留当前草稿，独立 PDF 继续使用其现有菜单。Browser 187 注入一次 WASM 启动故障后再用 Enter 重试，并检查可用画布和错误提示。Native 178 复验签名模块、多文档和系统另存。固定 PdfCraft WASM 编译检查及 13 项专项单测通过。[PDF 三端运行](https://github.com/engcapa/taomni/actions/runs/47597663827)
- 评审 P3-2。DOC 和 PPT 二进制转换器的 Rust 依赖、绑定工具与 Craft 统一到 `wasm-bindgen 0.2.129`。签名构建只安装一次工具链，转换器编译和前端输出支持独立的 `TAOFFICE_LEGACY_WASM_ROOT`。两个 Release WASM 均使用真实旧格式样本转换并独立读回 DOCX 表格和 PPTX 页序，生产 Vite 配置打包了实际转换 Worker。待 053/054、059/060 核对同源签名产物、转换、保存和重开。[构建工作流](../.github/workflows/build-vnc-frontend.yml)

- WordCraft 和 DeckCraft 以文档 ID 和引擎修订关联原路径保存、取消和自动草稿。Word 066/067 覆盖恢复，PPT 177/189 覆盖撤销解除关闭保护、保留后恢复在第二个文档中的编辑，以及独立读回保存件的页数和媒体。DeckCraft 固定源码通过 WASM `cargo check`，补丁重新应用后与生产构建读取的 diff 逐字节一致。共享 Craft 和 PDF 的 12 项前端单测通过。候选 `ed6597f498047318cf608fa868a4ce05bc3bcd78` 已提交三端验证。[Word 草稿提交](https://github.com/engcapa/taomni/commit/a8fcd1dd6) · [DeckCraft 三端运行](https://github.com/engcapa/taomni/actions/runs/47596064435)

- `8d20b1a09` 使共享 PDF 按文档和引擎修订确认实际写入的副本。取消继续保留编辑，撤销回洁净版本释放关闭保护。引擎在文档状态变动时通知宿主，原先的全局键鼠轮询已移除。用例 178/187 检查系统另存、撤销及独立读回。GridCraft 和 PdfCraft 补丁均以固定上游重生成并复核。该候选的 Linux Native 在安装系统依赖时遇到 Ubuntu 镜像连接失败，35 分钟后超时。[PDF 保存回归](https://github.com/engcapa/taomni/actions/runs/47588941159) · [Linux 构建日志](https://github.com/engcapa/taomni/actions/runs/47588941159/job/145892208855)
- `3e41622a2` 为 GridCraft 接入按工作簿和修订的自动草稿、保留和丢弃。关闭时保留会先提交活动单元格，后台在输入提交后序列化。File → Info 可打开版本历史和草稿；恢复受保护工作簿时继续依据原件识别副本保存要求。089/090 核对重载或重启、公式、备份还原与原件摘要。固定 GridCraft WASM 构建检查、48 项 Vitest、类型检查及 QA 审查通过。选集 SHA-256 为 `59e833a05d82ee49f43548e5c96265433193917f27a0f3561ba86cddc3d06f2d`。[Excel 草稿运行](https://github.com/engcapa/taomni/actions/runs/47591086746) · [选集](https://github.com/engcapa/taomni/actions/runs/47591086746/artifacts/15962612802)
- `4650df2a7` 接入 PDF 加密草稿。后端按已安装模块授予草稿租约，PdfCraft 继续保存副本。共享工作区与独立预览复用同一写盘及恢复协议。187/188 验证保留草稿、Vault 锁定反馈、解锁后恢复及保存件读回。PDF 切换到真正的共享容器前只挂载宿主，独立窗口只挂载一次编辑器。固定 PdfCraft WASM 构建检查、16 项 Vitest、类型检查、`check:refactor` 和 QA 审查通过。仍需补 091/092 的表单与加密原文件覆盖。
- `8a688114a` 根据原始回执修正转换用例。053 的 DOC 编辑被 Aptos 缺失提示遮挡，053/054 先按 Escape 回到画布。059 下载件保留两页原标题，第一形状是转换器生成的 `Slide 1`。059/060 现在直接核对每页指定文字、页数和原件摘要。[Word 失败原件](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15961633170) · [PPT 失败原件](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15962081212)
- `a06cf1fdf` 的 Browser 183 在三端通过，三个分片回执分别为 `receipt-run-20261206-004000-586200767`、`receipt-run-20261206-002402-789230800`、`receipt-run-20261206-002750-049455000`，用例 SHA-256 为 `1db499a851bcadc61f161e6b6416b0b9e1d968bb9a9792e73fd4c3b8dc0d63b4`。这些分片还有其他失败。Native 034 的 Windows 回执停在批注后脏状态等待，macOS 截图显示窄窗口中的换序点击命中缩放滑块。[Linux](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15961569116) · [Windows](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15961930536) · [macOS](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15960699257) · [Windows 034](https://github.com/engcapa/taomni/actions/runs/47581696651/artifacts/15960983914) · [macOS 034](https://github.com/engcapa/taomni/actions/runs/47581696651/artifacts/15960552547)

- 评审 P0-3 已接入核心关闭请求交接。关闭时保存遇到原件变化，显示当前文档的冲突对话框，Esc 返回画布并保留草稿。关闭保存遇到同时发生的编辑时，按最新修订最多再保存两次，用例 062/183 检查焦点和保留状态。
- 评审 P0-2 的 GridCraft 固定源码已有 `settle_drafts()`，会提交格内输入和文本框。需要改的是 Web 桥在实际写盘前调用的 `sync_saved()`。现在完成写入后按工作簿 ID 和修订确认，并保留同时发生的编辑。GridCraft 的全量撤销接回关闭保护解除。检测到敏感度标签、SVG、表格或透视表部件时，保存导向独立 XLSX 副本，176/186 校验副本内容与原件摘要。184 用普通工作簿核对原路径冲突。已通过固定 GridCraft WASM 源码的 `cargo check` 及前端专项单测。

- 053/054 和 059/060 已迁移到 Craft。Browser 校验实际下载的 OOXML，Native 使用签名模块、系统选择器、磁盘读回和重新打开。按 AC-12 和 UI-BTN-03、UI-FBK-02/03、UI-FND-03a/04/07a、UI-DLG-04/12、UI-FOC-02 和 UI-KEY-04/06 核对转换和另存。保留了原件摘要、表格及第二页或第二张幻灯片的断言。Word 转换稿内表格编辑和实际系统 IME 仍需补验证。[Word 054](../qa-ui-auto-tests/cases/TC-TAOFFICE-054-word-legacy-native.testcase.yaml) · [PPT 060](../qa-ui-auto-tests/cases/TC-TAOFFICE-060-ppt-legacy-native.testcase.yaml)
- 转换提交 `f64e30b38519d1bfce3c000e5d47c64a8fb568ed` 的 12 项前端单测、三项 OOXML 读回工具测试、TypeScript 检查、`check:refactor` 和 QA 目录审查通过。构建修复提交 `a06cf1fdfffb2915e3a5ff494fa987bfd8d825e9` 的 15 项 CI 流水线契约通过，已发起三端同源验证并取消由其替代的转换候选运行。[已取消的运行](https://github.com/engcapa/taomni/actions/runs/47583810130)
- `a06cf1fdf` 的 Browser 各平台 127 项，Native 为 Linux 和 Windows 各 142 项、macOS 139 项。选集包括 053/054、059/060、保存冲突、PDF、冷启动、联动专项、`ui-contract` 和完整 `crash-regression`。选集 SHA-256 为 `6d29062f25730dbedf389282c70384552fab49d46c1cc56e7a9faa8268cf9c8c`。继续跟进同源构建与分片。[三端运行](https://github.com/engcapa/taomni/actions/runs/47584223675) · [选集](https://github.com/engcapa/taomni/actions/runs/47584223675/artifacts/15959514104)
- `e0d86ba12da8e391f96c86450f2c3b30ae17794d` 的三端 Browser 在 PDF 预览构建步骤缺少 `wasm-bindgen`，受影响分片无用例回执。新工作流统一构建 PDF 和 Excel WASM/JS，各平台按用例能力下载。该基线的三个 Browser 分片 6 已通过 `TC-FILE-OPEN-008`，用例摘要为 `2da0b275cd0c68c64d548737c1edfcdc9ef49748716da0bad661405f0f37b60a`。Native 核心三端均已构建，继续核对分片 062、178、180、184、185。[基线运行](https://github.com/engcapa/taomni/actions/runs/47581696651) · [PDF 构建失败](https://github.com/engcapa/taomni/actions/runs/47581696651/job/145872108622) · [Linux](https://github.com/engcapa/taomni/actions/runs/47581696651/artifacts/15960070519) · [Windows](https://github.com/engcapa/taomni/actions/runs/47581696651/artifacts/15959699440) · [macOS](https://github.com/engcapa/taomni/actions/runs/47581696651/artifacts/15959643367)
- 原路径保存冲突与画布焦点修复分别在 `cf0832710`、`4e41869f9`。Word 062、Excel 184 和 PPT 185 已在 Linux 通过。当前仍须收齐三端同源运行结果，再推进草稿恢复、旧用例业务覆盖和最终发布验收。

- Word、Excel、PPT 收到原路径写入冲突时复用共享对话框，可查看只读磁盘版本或另存当前稿。取消以及另存成功后，当前标签保留草稿和关闭保护。失焦期间收到冲突时，在原文档内提供处理入口。`TC-TAOFFICE-062` 从签名 WordCraft 打开文件，使用另一份有效 DOCX 复现冲突，并独立检查原件和副本。适用 UI 规则为 UI-FOC-02、UI-DLG-04/06/07/09 及 UI-KEY-02。原 062 的节方向、段距、增减缩进和功能区导航仍列在恢复覆盖待办。
- `4e41869f903fa0d65cc88dbe47d4b0d474c464d8` 的 Linux/Xvfb QA Release 核心与签名 Word 0.6.30 同源通过 062。原路径保存和重开、Esc 后再次保存、只读查看、系统另存取消及重试均通过，独立读回校验了外部原件和草稿副本。回执为 `receipt-run-20261206-010119-723291296`。核心 SHA-256 为 `0d5ea4be6aea8740488b8b560261557c7943325aaa23fbadad0e9c82d718a8f7`，包 SHA-256 为 `6e82581d5853209e97f912b20aa53141012356d366ce604e4a2ed0d167f9115a`，用例 SHA-256 为 `9b308c9f1bebcad7c2f8098758c99a3b5a649ac7fad54475e5a1a6ad4ba19524`。
- Linux 签名 Word 0.6.30 在 `cf0832710` 上通过 062 的原路径写入、重开、冲突对话框和 Esc 后草稿检查。第 59 步重试时，宿主已聚焦 iframe，沙盒内画布仍收不到快捷键。核心 SHA-256 为 `0d5ea4be6aea8740488b8b560261557c7943325aaa23fbadad0e9c82d718a8f7`，回执为 `receipt-run-20261206-002253-359135250`。
- `4e41869f9` 使 Craft iframe 获焦后恢复画布键盘输入。Browser 183 在该提交通过，覆盖 Tab 循环、Esc 返回、再次保存、导出 DOCX 和外部文件摘要。回执为 `receipt-run-20261206-002831-413607703`。冲突、快照、草稿及核心文档入口的 19 项 Vitest 和主机写入等 16 项 QA 单测通过。`pnpm check:refactor`、类型检查和 QA 目录审查通过。[Browser 183](../qa-ui-auto-tests/cases/TC-TAOFFICE-183-word-save-conflict-browser.testcase.yaml)
- Word 0.6.30 的 `4e41869f9` 签名包在 `cf0832710` QA 核心上通过 Linux 兼容性试跑的 062 全部步骤。已再次触发冲突、查阅只读磁盘版、取消系统另存、成功导出草稿并独立读回，外部 DOCX 摘要保持一致。包 SHA-256 为 `6e82581d5853209e97f912b20aa53141012356d366ce604e4a2ed0d167f9115a`，用例变体使用该包的安装输入。回执为 `receipt-run-20261206-003528-965497159`。
- 同一 Linux 核心与 Word 签名包的 175 也通过，覆盖两种原路径保存、语言切换、功能区与独立标签。102 首轮在第二页正文将光标识别为标点，已改为画布检查文字内容，磁盘读回仍核对完整句号和分页符。102 单跑通过，回执为 `receipt-run-20261206-004433-495642521`。175 的分片回执为 `receipt-run-20261206-003858-896804422`，该分片包含 102 的首轮失败。Excel 0.4.48 的发行配置和原生握手版本一致性单测已通过。
- `4e41869f9` 的 Linux 核心和签名 Excel 0.4.48、PPT 0.3.39 通过 184、185。两项各用一份真实外部文件复现冲突。独立核对只读磁盘版和原件摘要，取消系统另存后再次保存，读回副本中的编辑和保留内容。回执 `receipt-run-20261206-012211-249867151`，用例 SHA-256 分别为 `62b365682969b392ff664315b197177759a22ca3a66f73ad3c4bd3450b3e4422`、`b0cd2354e367a777544e7fcbf4e0ee75a0073175b299a669ced58c89991b8ec4`。[Excel 184](../qa-ui-auto-tests/cases/TC-TAOFFICE-184-excel-save-conflict-native.testcase.yaml) · [PPT 185](../qa-ui-auto-tests/cases/TC-TAOFFICE-185-ppt-save-conflict-native.testcase.yaml)
- 同一 Linux 候选的 176、177 通过，覆盖保存、重开、功能区与独立标签。040 首轮的中文 OCR 区域裁掉表格文字下缘，保留原截图并扩大取样范围，仍核对完整的「已审阅」及 OOXML。040、176 复跑回执为 `receipt-run-20261206-011220-828785875`，177 回执 `receipt-run-20261206-010342-841435212` 包含 040 的首轮 OCR 失败。Excel 和 PPT 包 SHA-256 分别为 `0789ceeb291fba30238b7ad7bc7bf491404494ec3fa7f2054d3a65bee862d6f3`、`387d9115cd743dabedb2038c32e37d6705063437c7cbeefcc37e2a31bcbbc876`。
- Excel 0.4.48 在同源 Linux QA Release 上通过 050、110，验证 XLS、XLSB、ODS 和含宏 XLSM 的兼容阅读及文件边界。回执为 `receipt-run-20261206-013517-711217371`。
- `4e41869f9` 的 Linux QA Release 与四个签名模块通过 034、178、180。PDF 批注、改页序、另存、重开及共享画布切换均通过。四个模块启用后正常退出并重启，欢迎页的 Office 编辑器和资源请求均为零。文件浏览器首次打开 Word 后，协议只提供 Word 的入口、沙盒与 WASM。回执为 `receipt-run-20261206-015047-309355211`。PDF 0.3.27 包 SHA-256 为 `31680963331e00da87f8af5961f3c0a22113272df8ed81a4ad962e42967a4972`，180 用例 SHA-256 为 `08a6f57a0d67ef6a2af55e263ebc915539fdfffd524565f1e0f46e8fb5a0657f`。

- `7db9ba182` 接入 Craft 编辑器内打开文件的工作区标签、更新 Word/Excel/PPT 的功能区布局，并修复 Word 隐式东亚字形回退。Word 0.6.27、Excel 0.4.44、PPT 0.3.36、PDF 0.3.26 属于这批候选。
- Windows 已用用户提供的 DOCX 副本复现并验证字体修复。旧版 `29b4fb411` 报告 Aptos 缺失。Word 0.6.29 复跑时引擎缺失列表为空，第一页可见中文。原件 SHA-256 与输入副本相同。仓库内的 181、182 在 `322632fde` 上另行验证了已安装字族和确实缺失的对照字体。用 181 的合成 DOCX 复现相同的隐式字体路径。
- Windows 已实测从 Word、Excel、PPT、PDF 编辑器内打开第二个文件、取消选择器、切回原标签、重开同一路径激活已有标签。PDF 还验证了同名不同路径各有标签、切换保留插入的 PDF 页面、两个原件的字节保持一致。175～179、125、129 在前一候选通过，右侧收起改动后的 175～177 通过回验见下方。
- 180 已通过 Windows QA Release。退出重启后，欢迎页有零个 Office 画布和零次 Office 资源请求。通过文件浏览器打开 Word 后，协议只提供 Word 的 `index.js`、沙盒 HTML 和 WASM。回执 ID 为 `receipt-run-20261205-140721-981221600`。核心从 `f63736665` 构建，用例使用了 180 的 YAML 引号修正。核心 SHA-256 为 `92a9829150ac38acb153fb25d49e96b3a8bbb75236ad0397eb35c81078ac2c0b`。
- Windows 的 186 项完整选集最近一次全跑使用 `f63736665`，结果为 111 通过、74 失败、1 跳过。175～182 和 Notepad 108～110 均通过。四个分片的回执 ID 尾部为 `140837-605531700`、`143838-804592700`、`151312-445740000`、`154426-949399200`。选集 SHA-256 为 `28d3592c8e7bff9345f9095dd90ba9c0425b56cfb40f2cc54b15deab4cd7396c`。当时跳过的 `TC-FILE-OPEN-008` 已用 POSIX SSH/SFTP 在 `4ce1c2e48` 单跑通过。最终候选全量回归仍待执行。
- 034 和 040 已在 Windows 验证系统另存选择器、重开、PDF 标准批注与页序、PPT 文本及换序，并独立读回保存件。共用的 Craft 宿主保留 DOCX、XLSX、PPTX 原件在成功另存副本后的草稿和关闭保护。单测覆盖取消后重试、写出副本后仍可保存原件。
- Windows 的 129 抓到 Explorer 新建对话框查询完整模块目录后，已打开的隐藏编辑器重载并等待超时。核心已区分目录读取和生命周期撤销。129 在新核心上创建九类文件、核对 PDF 共享画布，并检查返回 Word 后的草稿。178 加入带未保存页切到 Notepad 再返回的操作。
- Excel 兼容阅读使用独立原生宿主。0.4.45 的清单与现有宿主握手版本 0.4.43 不一致。`55c3ee947` 将两者同步到 0.4.46，Windows 的 050 和 110 已在签名包上通过，覆盖 XLS、XLSB、ODS 和 XLSM。
- Windows 隔离 QA Release 候选 `322632fde` 的专项为 10 通过、0 失败、0 跳过。选集为 Notepad 108～110 和 TaOffice 034、040、050、110、112、125、129。回执为 `receipt-run-20261205-174905-029997400`。核心 SHA-256 为 `25c5f37c5284705766cb3b2f8304bb7502e7bd1dd27ca85997840f4a52cf9864`。
- 102 在同一个核心和 Word 0.6.28 上通过。迁移后的用例实测键盘拆段、合并、撤销、原路径保存和重开。读回确认段落顺序、粗体、表格、页眉页脚和分页符。回执为 `receipt-run-20261205-175908-919136500`。用例 SHA-256 为 `49471a7ec58a5ced49e0d91d066cf703d9a053aff49590bb9a11b254237635da`。
- `322632fde` 的 Windows 手测回归为 11 通过、0 失败、0 跳过，覆盖 Mobile 013 和 TaOffice 121、164、175～182。回执为 `receipt-run-20261205-180058-323487700`。
- `4ce1c2e48` 将 Word、Excel、PPT 的收起按钮移至功能区右端。折叠后，展开按钮位于上一行右端，「三」菜单仍是首行第一个控件。Windows QA Release 的 175～177 已实点两处按钮。Word 画布从 533 增至 627 像素，Excel 网格从 474 增至 566 像素，PPT 画布从 477 增至 569 像素，重新展开后均恢复。177 首轮在重开后点到旧坐标。按 `42dce663c` 的点击位置复跑，112、177 均通过，PPT 保存件读回共有三张幻灯片。

- PPT 功能区展开修复在 `666aad2e3`，`fe57411fb` 补了保存重开后二次折叠的验证。PDF 标签与共享编辑器同步修复在 `29b4fb411`。最初的交接 checkpoint 更新 `TC-TAOFFICE-180`，加入退出确认和 Vault 按需解锁。
- 已有三系统 GitHub 回执使用 `ffda56bc7`。Windows 的 Word 和 PPT 中文字体专项通过，三系统冷启动用例停在退出确认，macOS 的 PDF 另存停在系统保存面板。最终候选需取得同源回执。[GitHub 基线运行](https://github.com/engcapa/taomni/actions/runs/47465856602)
- 发布前优先跑通冷启动和用户手测专项，随后恢复旧用例的业务覆盖，收齐完整回归、原应用兼容性、性能与 G1～G11 回执。签名资产校验和安装、升级、回退均通过后再完成生产发布。

## 早期 Windows 验收基线

历史候选 `4ce1c2e48` 使用隔离 QA Release `com.taomni.app.qa` 和 QA 测试密钥签名包。核心二进制 SHA-256 为 `67fd6e253b0de45ecbbe0171e18d981947f560a97df87065a67d8663e172d15e`。原始报告未发布，后续用最终候选重跑以下选集。

| 选集 | 通过 / 失败 / 跳过 | 历史回执 ID |
| --- | --- | --- |
| Native 右侧收起、原路径保存及多标签 175～177 | 2 / 1 / 0 | `receipt-run-20261205-183028-081457700` |
| Native 更新坐标后的 112、177，及 SSH 探测 | 2 / 1 / 0 | `receipt-run-20261205-183410-152027800` |
| Windows Native `crash-regression` | 34 / 9 / 0 | `receipt-run-20261205-183757-028713000` |
| Browser `crash-regression` | 28 / 11 / 0 | `receipt-run-20261205-182508-287692100` |
| Browser 三个首页加载超时用例复跑 | 3 / 0 / 0 | `receipt-run-20261205-183124-785926900` |
| Browser `ui-contract` | 56 / 33 / 0 | `receipt-run-20261205-184053-464404100` |
| Native `TC-FILE-OPEN-008` 使用 Bash 的 POSIX SSH/SFTP | 1 / 0 / 0 | `receipt-run-20261205-190340-812129100` |
| Native Word 用户样本，使用 181 的变体 | 1 / 0 / 0 | `receipt-run-20261205-190410-976648000` |
| Native Word 原路径保存冲突，使用 062 的探测变体 | 0 / 1 / 0 | `receipt-run-20261205-190439-398456700` |

- 43 项 Native 崩溃回归约 25 分钟后生成汇总并退出。007 在粘贴步骤失败，034、040、050 在填写签名包路径时失败，均报告 `QA window not foreground` 以及 `fg=0`。同一时段 `OpenInputDesktop` 返回错误 5。这四项需要在解锁且能获取前台的桌面上重跑。054、060、069、071 停在旧 Word/PPT 渲染器选择器，先用 Craft 的实际控件复现原业务再迁移。008 从 SSH 会话启动卡在就绪断言，换用标准 Bash 提示符后通过完整用例。[Windows Native 指南](../.agents/skills/qa-ui-auto/references/native-testing.md)
- Browser 崩溃回归有三项在 Vite 冷加载时超时，预热后全部通过。其余为 033（PDF）、039、059、068（PPT）、053、070（Word）和 120、122（Visio）。120 的独立读回发现连接器与原几何或分组脱离，同一固定样本在较新的 Windows Native 121 通过，优先检查浏览器预览使用的图形资源与解析路径。122 仍点击旧的 diagrams.net 顶栏 File 菜单。Browser 的 `ui-contract` 尚有 33 项失败，原始报告保留具体断言。最新版的全量 Native 和单独的 Native `ui-contract` 尚待收齐。
- 历史 Word 冲突用例在编辑 `planning-notes.docx` 并用外部文件覆盖后，Ctrl+S/Cmd+S 停在等待对话框。底部提示 `conflict: The document was replaced or modified on disk`。修复和回归用例见分支当前实现。[Craft 宿主](../src-tauri/crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx) · [冲突对话框](../src-tauri/crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx) · [062 用例](../qa-ui-auto-tests/cases/TC-TAOFFICE-062-word-save-original-native.testcase.yaml)

## 接手入口

- 从 GitHub 分支 `feat/taoffice-craft-embed` 的最新交接提交接手，核对 `git log -5 --oneline --decorate` 与 `git status --short`。[GitHub 分支](https://github.com/engcapa/taomni/tree/feat/taoffice-craft-embed)
- 产品目标是让用户在文件浏览器打开真实文件，沿 WPS、Microsoft 365 的常用路径完成编辑、保存并继续工作。用 v2 的 §6 工作包、§8 全部 AC/V 条目，以及同一真实文件的参照截图验收。旧交接保留了样本和历史行为，新渲染器需要重新验证这些行为。[v2 设计](taoffice-redesign-v2.md) · [原交接](taoffice-redesign-v2-handoff-2026-12-03.txt) · [WPS 参照与截图](taoffice-research/wps-linux-20261203/README.md) · [四份原型评审](taoffice-redesign-v2.6-review.md)
- Word、Excel、PPT、PDF 分别使用 WordCraft、GridCraft、DeckCraft、PdfCraft。模块入口在 `src-tauri/plugins/taoffice-*/renderer/`，共享宿主和沙盒适配在 `src-tauri/crates/taomni-plugin-api/frontend/craft/`。升级时核对源码 revision、发布 ZIP 摘要、配套词库、许可证、补丁和匹配的 WASM/JS，按受影响插件各自递增版本。旧格式转换、Excel 兼容阅读、Vault 和草稿恢复各有独立职责，清理旧 UI 前核对仍在使用的入口。[集成记录](taoffice-research/craft-web-embed-2026-12-04.md) · [源码固定与编译](../scripts/taoffice-craft/compile.py) · [打包](../scripts/taoffice-craft/build.mjs)
- 文件浏览器已有“新建 → TaOffice”模板，见 `f569d5fae`、`9943914c7`。Project、Image 保持原产品范围。Visio 继续使用 diagrams.net，验证范围包括用户点名的编辑和菜单定位。Notepad 使用 Code Workspace 的语法能力。后续设计按“一个独立问题、一个可复现用例、一个可回退的 checkpoint”推进。

### 构建和验证

1. 从当前分支记录完整源码 SHA。使用 Node 22、pnpm 10、仓库所需 Rust 和 Python QA 依赖。本机执行单测、静态、契约和构建检查。Browser、Native、安装、升级、回退及签名验收通过 GitHub 工作流执行。[仓库验证规则](../AGENTS.md) · [QA 运行手册](../qa-ui-auto-tests/ci/README.md)
2. 生产构建按模块固定源码、词库、补丁和 WASM/JS 工具链。Excel 与 Project 的原生宿主版本与各自签名清单一致。签名包、QA Release 核心及分片均按同一候选 SHA 复核。[Craft 编译入口](../scripts/taoffice-craft/compile.py) · [签名前端工作流](../.github/workflows/build-vnc-frontend.yml)
3. 用 `gh` 发起三端运行。对完成的分片保留 GitHub 原始资产位置、`runner_receipt.json`、`summary.json`、选集摘要、受影响用例摘要、运行环境与包身份。及时清理查验后的下载压缩包、构建输出和临时测试目录。[分片证据采集](../qa-ui-auto-tests/ci/README.md)

```bash
gh workflow run qa-ui-auto-platforms.yml --ref feat/taoffice-craft-embed \
  -f scope=selected -f head="$(git rev-parse HEAD)" \
  -f platforms=linux,windows,macos -f modes=browser,native \
  -f native_release=true -f tags=taoffice,ui-contract,crash-regression \
  -f case_ids=TC-NP-108,TC-NP-109,TC-NP-110,TC-FILE-OPEN-008
```

## 上生产待办

先收齐当前候选 Linux、Windows、macOS 的 Browser 与 Native 回执。优先核对 027/028 的 Project 草稿、034 的批注与页序、049/050 的兼容工作簿并行、068/069 的幻灯片编辑、089/090 的 Excel 恢复、118/119 的连续节分页、122/123 的 Visio 语言与冲突、124/128 的工作区路由和模板、175～178 的导出与撤销，以及 187～189 的启动、草稿和恢复。每个分片记录选集、用例摘要、安装包与原始回执。继续迁移仍依赖旧控件的用例。签名安装、更新、回退及 G1～G11 均需同源结果。

### 评审剩余开发与验收

| 评审事项 | 接续工作与完成条件 |
| --- | --- |
| P0-1～P0-4 保存、撤销与恢复 | 收齐签名候选的批量编辑、写入冲突、取消另存、全量撤销和强退恢复回执。核对文档修订、关闭保护及原件、备份和草稿的独立读回。优先 062、065/074/092、066/067、089/090、176～178、184/185、187～189。 |
| P1-1 系统字体 | 为 GridCraft、PdfCraft 接入受预算约束的字体回退，复用按字族和样式的宿主读取。先核对固定源码的字体注入能力，再补含 CJK、实际粗体和确实缺字体的用例。Word、PPT 用 181/182 核对签名引擎并测首开和重开。 |
| P1-2～P1-4 PDF、Visio、Excel | 复验 PDF 共享编辑器的失败重试和标签归属，Visio 语言、冲突对话框和连线标签，Excel 同时打开两个大型兼容工作簿及远端视口滚动。记录 049/050 的打开、滚动 p50/p95，检查关闭后的会话回收。 |
| P1-5 DeckCraft 译文与 PDF 导出 | 补简繁中文剩余可见词条，在真实母版、动画、审阅及放映视图验收。复验 175～177 导出 PDF 后原文件、草稿、关闭提示和副本内容。 |
| P2-1 Craft 菜单 | 将关闭文档和切换文档接到工作区现有动作，沿原标签的关闭保护处理保存、取消和焦点返回。用多标签和只读文档复验 124、175～178。 |
| P2-2 Project 大文件传输 | 评估受模块租约控制的临时文件句柄或二进制分块，替换大文件 Base64 传输。保留 MPX→MSPDI 和 MPP 导出的独立容量边界，用 056 校验接近上限、取消清理和内存峰值，并复验 028 的重启恢复。 |
| P3-1/P3-2 旧路径与工具链 | 完成旧用例迁移后，核对签名模块及兼容格式消费者再清理旧依赖和构建监听。用固定 `wasm-bindgen` 工具链核验四个 Craft 签名包，复跑 DOC/PPT 二进制转换的 053/054、059/060，保存真实输出及重开回执。 |

### 1. 跑通手测问题的专项

- [ ] 在 Windows、macOS 和下一轮最终候选复验 062、184、185，检查取消及复制后原件摘要、当前草稿、只读磁盘版、副本内容和画布焦点。补齐对应窗口的浅深主题、字号端点、IME 与 macOS 原生快捷键回执。
- [ ] 用同一候选构建 QA release 核心和四个独立签名模块。确认包版本、源 SHA、平台、摘要和 detached 签名，使用隔离的 QA 配置走商店安装、启用，再从文件浏览器打开原件。
- [ ] 在最终候选复跑已有三端回执的 180。启用 Vault 按需解锁及四个签名模块，确认退出并等待旧进程结束。重启后核对欢迎页的 Office 编辑器、签名资源请求均为零，再从文件浏览器打开 `VariousPictures.docx`，核对只加载 Word。保留 `native-application-restarts.jsonl` 与 `office-startup-*.json`。[冷启动用例](../qa-ui-auto-tests/cases/TC-TAOFFICE-180-cold-first-use-native.testcase.yaml)
- [ ] 在最终候选复跑 175～179、181～182。177 在首次展开和重开后各采集功能区截图与画布几何，并读回新增幻灯片。178 覆盖同名文档、快速切换、取消关闭及取消另存，保留原件和副本读回。181、182 在 Linux、Windows 保留字体截图和实际引擎缺失列表。
- [ ] 运行生命周期 Rust 专项及并发 native 重现，核对保存租约和撤销。跟随系统语言与显式切换分开实测。配对比较启动、字体和 PDF 原始耗时，记录采样条件及 p50/p95。

### 2. 恢复旧版行为覆盖，补齐 WPS 和 Microsoft 365 对照

- [x] 核对前两次 GitHub 运行的 16 个分片摘要 SHA-256。43 个用例至少失败过一次，各分片均报告 0 跳过。已登记失败步骤、预期业务结果和原始截图位置。[历史回执复核](taoffice-research/craft-hosted-regressions-2026-12-05.md)
- [x] 将 Native 034 和 040 迁到 Craft，并在 `322632fde` 验证 PDF 批注和页树、PPT 内容及页序、系统另存、原路径读回和重开。
- [ ] 收齐 034、040 和已迁移的 053/054、059/060、068/069 的同源 GitHub 回执。继续迁移 070/071，补 Word 旧格式的表格编辑与 IME，保留画布操作、独立读回及保留内容的断言。
- [ ] 收齐 061、118、119 的同源三端回执。061 操作横向纸面、1.5 倍行距及样本定义的 36 pt 缩进，再独立读回原路径的段落、纸面、表格和页眉。118/119 复验仅第二节横向、连续分节落盘、撤销重做、中文编辑及重开。实际系统输入法候选窗口及焦点仍需 Native 回执。[061](../qa-ui-auto-tests/cases/TC-TAOFFICE-061-word-save-original-browser.testcase.yaml) · [118](../qa-ui-auto-tests/cases/TC-TAOFFICE-118-word-pagination-browser.testcase.yaml) · [119](../qa-ui-auto-tests/cases/TC-TAOFFICE-119-word-pagination-native.testcase.yaml)
- [ ] 对照历史 Windows/macOS 共同失败的选集。034、040、102、112、125 已迁移并有 Windows 专项回执，仍须在最终候选复跑和完成跨平台验收。其余待核对用例包括 Word 054、071、104、114、119、140、150，Excel 073、090、094、098、106 和 `TC-UIC-DLG-excel-find-native`，PPT 060、069、076、078、082、084、086、088、096、142 及 Picture Align、Slide Show 两个 native 对话框用例，PDF 074、080、092、100 及 Protection、Split 两个 native 对话框用例。macOS 的 `TC-EXPLORER-013` 和 `TC-MOBILE-013` 分别核查编辑器多一行和控制状态偏差。[历史失败清单](taoffice-research/craft-hosted-regressions-2026-12-05.md)
- [ ] 按 v2 §6/§8 和各原型建立“设计条目 → 参照截图/操作 → 当前用例 → native 回执 → 缺口”对照。固定源文件、窗口尺寸、缩放、字体和选区，分别保存参照与 TaOffice 的操作前后截图。对下表每个场景登记已有 case ID，缺项新增 native case；逐项核对完整的 AC 和 V 清单。对每条缺口记录负责模块、修复提交、对应平台和可重复验证的完成条件。[Word 原型](taoffice-prototype-word.html) · [Excel 原型](taoffice-prototype-excel.html) · [PPT 原型](taoffice-prototype-ppt.html) · [PDF 原型](taoffice-prototype-pdf.html) · [恢复原型](taoffice-prototype-recovery.html)

| 验收对象 | Native 必测业务结果 |
| --- | --- |
| Word | 中文 IME、跨段选择、样式、查找替换、批注、表格、图片和文本框、节与分页、打印预览。读回内容和锚点，保留原有媒体、字段与复杂对象，重开后继续编辑。 |
| Excel | 输入、公式及跨表引用、选区与键盘、表签、行列插删、剪贴板、合并拆分、格式、冻结、筛选排序、图表和数据透视。检查离屏单元格、公式缓存、合并范围和媒体。用 WPS/Excel 再编辑并复存。 |
| PPT | 文本和图片、缩放命中、形状及连接器、层级、页面重排及隐藏/取消隐藏、母版、版式、备注、切换、动画和放映。按 presentation 关系解析实际页序，验证撤销、保存、重开和放映。 |
| PDF | 多文档、选择和标注、表单、页面操作、拆分、加密、涂黑/清理及离线 OCR。读回页序、字段、批注和保护状态，检查永久涂黑后的可提取内容，保留源文件与预期副本。 |
| 工作区及格式边界 | 新建各支持模板、中文命名、同名冲突、禁用插件、双击首开、原件/副本与取消、只读来源、旧格式转换与宏/签名保留。按真实声明检查 DOC/RTF/ODT、XLS/XLSM、PPT/ODP 等兼容路径。 |
| 数据与恢复 | 保存中外部修改、文件被锁、无写权限、空间不足、超限、连续保存、双窗口冲突、写入中断、重启后恢复、禁用/卸载/升级后数据所有权。用独立解析器核对原件、备份、草稿和副本。已接入 Craft 自动草稿，仍需验收强退后重启并恢复正确的文档修订。 |
| 其它模块与桌面交互 | 复验 Visio 的真实图形及菜单、Project 的交换文件/甘特图、Image 和关联文件打开，按 v2 补原应用继续编辑证据。逐个新控件检查键盘、IME、焦点、忙/错/禁用、浅深主题、字号端点、独立窗口。通过平台原生入口检查 Ctrl/Cmd 快捷键及 macOS 应用菜单。 |

- [ ] 对独立工作区和文件浏览器新建补足 native 对照。覆盖所有已声明模板的上下文菜单、命名/取消、中文输入、同名处理、实际写入目标目录、关联模块可打开并保存。130 已有 browser 用例，须核对对应 native 业务结果。
- [ ] 按 v2 的 AC-07/08 核对归档和其它文件消费者受核心变更的影响。验证支持格式的列出/解压、新建或保存副本、密码错误、取消及恢复。复核 Image、Video 等共享宿主消费者的打开、关闭、禁用及主视图交互。AC-13/14/17 记录 Project 交换文件、Visio 和 diagrams.net 可继续编辑的范围及原应用证据。
- [ ] 按 AC-09/10 复验 Vault 原件备份、时间线、恢复、跨窗口互斥及崩溃草稿。核对升级前创建的数据、禁用后重新启用、卸载保留数据及用户明确删除的边界。按 AC-11/12 检查旧格式的可编辑/只读提示、转换后的保存目标、含宏内容及签名状态。
- [ ] 收齐 Word 066/067、Excel 089/090、PPT 177/189 与 PDF 187/188 的同源跨端恢复回执。确认连续编辑期间会更新草稿，原件保存仅清理已提交版本。按恢复设计补应用强退、恢复失败和重试的结果。[恢复设计 §4.3](taoffice-redesign-v2.md#43-原路径保存与本地恢复) · [共享检查点](../src-tauri/crates/taomni-plugin-api/frontend/documentCheckpoint.js)

### 3. 完成最终候选的隔离 native 回归

分支 checkpoint 用于跨机器接续。本机执行单测、静态、契约和构建检查。Browser、Native 和安装等验收走 GitHub，适用选集全绿后执行发布门禁。最终候选覆盖全部适用的 TaOffice、关联 Notepad 和文件浏览器、受影响的核心及模块生命周期与恢复、`ui-contract` 和完整 `crash-regression`。逐项处理失败、意外跳过及缺失的回执。[仓库验证规则](../AGENTS.md) · [崩溃回归选集](../qa-ui-auto-tests/ci/crash-regressions.md)

`4e41869f9` 的三平台选集为各 159 项 Browser，Linux 和 Windows 各 186 项 Native，macOS 183 项 Native。最终候选用更新后的 HEAD 重新生成选集。

1. 用最终候选的完整 SHA 触发 `QA UI Auto Platforms`，指定实际平台与 `native_release=true`。复用同一 SHA 生成的签名包和 QA 核心。以回执核对来源、平台和包身份。
2. 在专项选择对应 case ID，例如 PPT 的 `TC-TAOFFICE-177`。用标签纳入 `ui-contract` 和 `crash-regression`。对每项用户手测问题保存截图、真实文件副作用和 `assert_no_runtime_errors`。记录源码 SHA、核心及模块身份、case/选集摘要、平台、回执和分片汇总。
3. 按 v2 V-05 用相同条件测基线和候选的 p50/p95。至少包括冷启动、首次到可编辑、输入/滚动到首帧、保存到落盘、PDF 切换、连续开关内存和大文件。核对 v2 预算，如首次可编辑 p95 相对基线 +200 ms 以内、输入首帧 p95 ≤33 ms、≤10 MB 文档持久保存 p95 ≤800 ms、适用 RPC 往返 p95 ≤120 ms、连续开关标签 20 次后的常驻内存增幅 ≤15%。使用真实时间边界，单步自动化等待时长另记。
4. 每完成一项修复、用例迁移或验证批次就做 Conventional Commit checkpoint，记录证据与余项。提交前跑 `pnpm check:refactor`、相关单测和 `PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -m qa_ui_auto.audit --gate`，按改动更新模块清单、测试与 testid 目录、迁移/备份 fixture、签名构建输入。及时清理已核验的下载压缩包、临时测试配置及过期产物，保留回执、关键截图、失败件、必要的读回文件和摘要。

### 4. 跨平台与生产发布

- [ ] 推送带 checkpoint 的分支，用同一 SHA 触发 `.github/workflows/qa-ui-auto-platforms.yml`，指定 `scope=selected`、`head=<候选完整 SHA>`、`platforms=linux,windows,macos`、`modes=browser,native`、`native_release=true`。随后按 v2 V-03 补齐发布适用的架构和执行矩阵。逐片核对回执，修复后提交新 checkpoint 并验证该 SHA。
- [ ] 用 WPS 和 Microsoft 365 原应用打开候选的保存件，检查修复提示、可编辑性、打印/放映、未改内容，再复存并独立读回。设计中依赖 Microsoft Project、Visio 等原应用的 AC 逐项保留证据；缺少对应应用或系统时登记待办，安排可用平台完成。
- [ ] 按 v2 V-06 和仓库 G1～G11 补齐同源 GitHub 发布回执，覆盖宿主签名与系统权限、Windows 保护、Linux noexec、帧性能、强退清理、启停、包/目录防篡改、core-only 依赖、RPC、profile 与 re-exec。走真实安装、升级、回退和数据恢复，验证独立插件版本与旧 core/模块兼容范围。每个门禁记录候选 SHA、runner、包身份及原始证据。[模块化发布要求](../AGENTS.md) · [G1～G11 工作流](../.github/workflows/qa-modular-gates.yml)
- [ ] 按变更归属复核 core 和插件发布 workflow。核心及模块一起变更时，在同一草稿发布核对两套资产。每个模块声明的平台均应有独立包、签名与 SHA256SUMS。验证升级目录序号、保留其它模块与 legacyUpgrade 名册、核心安装包及更新签名。先上传并验证所有引用资产，再发布签名 `modules.json` 和 `latest.json`。完成安装升级回验、最终回归汇总及回退验证后，按项目发布流程上生产。[模块发布工作流](../.github/workflows/release-modules.yml) · [批量模块发布工作流](../.github/workflows/release-modules-batch.yml)

## 用户手工测试问题逐项跟踪

用户使用的是 **QA 编译版**。下表的系统名表示已有回执或特定待测平台，接手可以使用任一受支持的本机桌面系统。用例编号省略的前缀为 `TC-TAOFFICE-`。

| 用户观察与预期 | 已落地的变更及证据 | 下一次签收要看到什么 |
| --- | --- | --- |
| Word、Excel、PPT 修改原件后点保存或 Ctrl+S 弹出文件选择框 | `dc745b9ad`、`484015e29`。175～177 在 Linux、Windows、macOS 均已验证原路径保存。用例走工具栏、取消另存、关闭重开、Ctrl/Cmd+S，再解析磁盘上的 OOXML。 | 最终候选重跑三个入口。用只读、旧格式转换、权限失败、原件外部变化和保存冲突样本验证正确分流，核对原件、副本、备份及选区。 |
| 每开一个 PDF 都有重复标签，打开也慢 | `57633feba`、`c3e3105dd` 改为一个编辑器、一排文档标签。`29b4fb411` 并行读取 PDF 和初始化编辑器，快速切换时仅采用当前标签的激活回执。178 覆盖同名文件、同路径重开、关闭及另存取消、保存读回。 | 在最终候选完成三系统验证。macOS 优先确认点击画布后 Cmd+Shift+S 打开系统保存面板。记录首份打开、第二份打开、已打开文档切换和连续关闭后的内存，并与改动前同样本比较。 |
| Windows 上 Word、PPT 明明有中文字体，仍提示下载或安装 | `a36845a6c` 使用 DirectWrite 按本地化字族选择常规字面，并从 TTC 返回系统选中的单个字面。`7db9ba182` 使用 DOCX 主题的正文默认字体并按需加载系统中文回退字族。Word 用户样本及 181、182 的对照测试均有 Windows 原生回执。 | 在最终候选重跑 181、182，关联 Windows 原生截图和引擎字体列表。 |
| Word、PPT 第一次打开到出现字体提示等待很久 | 按文档和主题的字族及样式读取系统字面，在 WASM 初始化期并行预取首批最多四项，并复用已加载字体。181、182 记录引擎就绪后的字体。 | 分开测首次和再次打开、全字体齐全和确实缺字体。从用户打开动作计到首次可编辑及提示出现。分解模块读取、WASM 初始化、字体查找/传输、文档解析，以同样本的 p50/p95 度量改动效果。 |
| 视图底部多一排“打开”等宿主按钮 | `dc745b9ad` 移除了重复操作栏。175～178 含宿主工具栏不可见断言。 | 逐个核对四个编辑器的空视图、已开文件和窄窗口。保留文件浏览器、主菜单的打开入口，以及键盘访问。 |
| 视图上方出现 `Original save status · busy: Module lifecycle timed out; retry the operation` | `b08789c69` 把大型已签名资源的校验和读取移出全局生命周期锁，返回前复核启用状态和版本。Rust 专项覆盖读取期间的文档访问及返回前的撤销。 | 运行 `reading_a_signed_frontend_allows_document_access_and_checks_revocation_before_returning`，再用 native 同时加载大模块及打开可写文件，验证初次保存租约、禁用/切换版本、失败提示和重试。 |
| Word、Excel、PPT 收起按钮在工具栏右端，折叠后展开按钮在上一行最右端 | `4ce1c2e48` 调整位置，保留首行第一个「三」菜单。175～177 验证画布高度及恢复，177 保存重开后可继续新增幻灯片。 | 最终候选重跑 175～177，同时覆盖窄窗口、键盘和不同系统中的控件位置。 |
| Word、Excel、PPT、PDF 都要跟随系统语言 | `a7be78919` 接入系统语言优先列表、应用显式选择和热切换，随包提供中文菜单字形。175～178 覆盖编辑后切换中英文。 | 四应用均验系统首选语言、手动覆盖、切回系统、实时切换保留文件/修改。核对实际菜单、子菜单、主要命令、对话框与缺字，补齐 PPT 等可见译文。 |
| 启用多个插件后 Taomni 启动慢，希望首次使用再加载 | `dc745b9ad` 延后模块发现和首次视图挂载。180 在 Windows QA Release 上完成正常退出并重新启动，欢迎页零 Office 资源请求，首次打开 Word 只加载 Word 资源。 | 用最终候选及各目标系统复验，补测其他插件首次使用、恢复上次打开的标签、启停和独立窗口，测启动耗时。 |
| Visio 双击 draw.io 图形编辑时乱跳，菜单出现在画布下方 | 179 通过 Linux、Windows、macOS native。系统指针打开顶层菜单及子菜单，双击图形修改标签，检查位置和文件。 | 最终候选复跑 179；核对缩放、滚动、窗口尺寸变化后的菜单位置、编辑框位置、Esc、焦点和保存重开。 |
| Notepad 左上方“Notepad”独占一行，横向菜单希望改成“三” | `2392504c5` 移除独立标题，`0ac7edec1` 把常用菜单归入左端“三”。`TC-NP-108` 覆盖工作区首行布局。 | 从空工作区、已有文件和新标签进入，验证首行位置、窄窗口、分类及键盘导航。Office 四应用及 Visio 同样复验左端“三”、子菜单和上移后的工具栏。 |
| Notepad 像 Notepad++ 一样高亮，按文件名自动选语言 | `d51c38a32` 复用 Code Workspace 语法，提供自动、手动选择。`TC-NP-109` 覆盖自动识别与切换，`TC-NP-110` 覆盖 16 种已打包语法的实际着色。 | 最终候选重跑 `TC-NP-108`～`110`，检查文件名识别、手动覆盖后回自动、未知扩展名回普通文本，以及中文输入。 |

### 已有回执如何复核

- GitHub `47387779142` 第二次尝试使用 `484015e29`。原路径保存和 Visio 专项在 Windows、macOS 通过，**整个工作流失败**。八个分片汇总为 Windows 96 通过、36 失败，macOS 93 通过、38 失败。该运行的 PDF 用例早于共享编辑器改动。[保存与 Visio 的运行](https://github.com/engcapa/taomni/actions/runs/47387779142)
- GitHub `47452786107` 使用 `c3e3105dd`。Windows 分片 1 的 178 通过，macOS 分片 1 在第 32 步系统保存面板失败，页面仍为待保存。Windows 汇总为 95 通过、37 失败，macOS 为 89 通过、42 失败。该次运行早于字体、语言和冷启动新用例。[共享 PDF 的运行](https://github.com/engcapa/taomni/actions/runs/47452786107)
- GitHub `47465856602` 使用 `ffda56bc7`。Windows 的 181 和 182 均读到「新宋体」且只报告对照字体。基线 180 在三个系统均停在退出确认。macOS 的 178 仍失败于保存面板。Linux 和 Windows 各为 97 通过、38 失败，macOS 为 89 通过、43 失败。[基线运行](https://github.com/engcapa/taomni/actions/runs/47465856602) · [Windows Word 字体分片](https://github.com/engcapa/taomni/actions/runs/47465856602/artifacts/15912760703) · [Windows PPT 字体分片](https://github.com/engcapa/taomni/actions/runs/47465856602/artifacts/15912134505)
