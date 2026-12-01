# TaOffice 重构设计与高保真原型评审（2026-11-29）

- 评审对象：[设计文档 v2.2](taoffice-redesign-v2.md)（本轮升至 v2.3）、[Word 原型](taoffice-prototype-word.html)、[Excel 原型](taoffice-prototype-excel.html)、[PPT 原型](taoffice-prototype-ppt.html)，以及本轮新增的 [恢复与草稿状态原型](taoffice-prototype-recovery.html)
- 评审基线：`feat/taoffice-document-modules @ 6795866f0`（合并 PR #909 `docs/taoffice-redesign-v2.3-prototypes`）
- 结论：设计文档的技术事实与仓库一致度很高，可作为实施输入；原型视觉与状态覆盖合格，但原 v2.2 与原型 v2.3 存在版本、范围、冲突语义三处硬冲突，且 §4.2「未改部件字节一致」在现有引擎上无法统一按字面满足。本轮已把文档升到 v2.3、修复原型、以三格式实测给出 §4.2 的新基线，并补齐备份恢复与草稿恢复两张状态图与状态原型。

## 1. 核对方法

| 类别 | 方法 | 范围 |
| --- | --- | --- |
| 代码事实 | 逐个读取 `module.json`、常量、导出面 | 8 个模块版本/状态/`kind`、原生宿主归属、文件上限（32/24/16 MiB、128 单元格、32×12 窗口）、`atomic_write` 能力、`ModuleDocumentPane` SDK 面、PPT 隔离通道 |
| 文档引用 | 21 个源码路径、16 个 UI-STANDARD 规则 ID、48 个相对链接 | 全部存在 |
| 用例编号 | 扫 `qa-ui-auto-tests/cases` | 现有最大 `TC-TAOFFICE-060`，拟用 061–068 不冲突 |
| 上游包 | 直连 npm registry 读元数据 | `@betteroffice/docx@0.6.1` 解包 37,309,091 B、`@betteroffice/pptx@0.6.1` 14,687,920 B、`@betteroffice/fonts-cjk@0.5.0` 57,634,090 B，与文档所写 37.31/14.69/57.63 MB 一致 |
| 原型 | `node --check` + 悬空 id 扫描 + 外部依赖扫描 + 令牌比对 | 三份文件语法通过、0 悬空 id、令牌已对齐仓库 |
| 保存保持性 | 新建可复现探针 | 见 §5 |

## 2. 设计文档：可信度结论

文档的技术事实层没有发现错误，以下声明均经复核成立：八个模块版本与 `status=provisional`、`kind=media`、`document.fileKinds/extensions` 路由；Excel/Project/Video 有原生宿主而 Word/PPT/PDF/Visio/Image 为模块前端；三处 Excel 上限与 `workbook/sheet` 的 32×12 窗口；`workspace/atomic_write.rs` 已具备替换前摘要复查与故障注入；PPT 渲染确实走 `sandbox="allow-scripts"` iframe + `MessagePort`；Word 兼容补丁 `wordXml.js` 的 `patchParagraphs` 只改命中段落并保留多 run 分布。

文档的弱项集中在**验收可判定性**与**状态面覆盖**，不在事实层。

## 3. 文档×原型的三处冲突与本轮裁定

| 冲突 | 原状 | 裁定 | 落点 |
| --- | --- | --- | --- |
| 版本与范围 | 文档 v2.2 把文本框、页面设置、Excel 冻结/筛选/排序/格式、PPT 备注/新增页/母版/切换/动画/连接器列为「后续增量」或「保留性验收」；原型自称 v2.3 并已实现 | 用户决定并入首批 | 文档升 v2.3，新增 §4.2.1 部件授权、DEC-07，§1/§4.4/§4.5/§6/§8 同步；原型去掉「v2.3 新增」标注 |
| 冲突第三出口 | 三份原型有「仍然覆盖保存」；文档 §1.1 与 AC-02 只有两个出口 | 用户决定降级为后续增量 | 原型置灰并标注「后续增量」；文档 §1.1、AC-02、新增 DEC-08 明确首批不得实现强制覆盖 |
| 原型未被文档引用 | 仓库内除原型自身外 0 处引用，且文档只提过一次「布局线框」 | 建立引用与版本表 | 文档头新增「文档版本 / 原型版本 / 代码基线 / 日期」表与三条原型链接，并声明原型不构成验收 |

## 4. 高保真原型：问题与处理

| # | 问题（原状证据） | 处理 | 状态 |
| --- | --- | --- | --- |
| 1 | 三份原型第 6 行引 `/vendor/lucide/...`（仓库不存在）并 `onerror` 回退 `cdn.jsdelivr.net/.../@latest`，断网即全部按钮空白；仓库其他原型均为 0 外部脚本 | 图标改为内联 SVG，删除外部脚本与轮询函数 | 已修，`https://` 仅剩 SVG 命名空间 |
| 2 | 自定义令牌（浅色 accent `#2f6fed`）与仓库 `theme.css`（`#1e40af` / 深色 `#6aa6f8`）不一致 | 对齐仓库令牌 | 已修 |
| 3 | 冲突框第三按钮可点击并直接 `setDirty(false)` | 置灰 + 「后续增量」文案 + 点击仅提示 | 已修 |
| 4 | 「保存并关闭」立即提示已保存而保存是 420 ms 异步，冲突态下仍会报成功 | 改为等待保存回调；冲突态转入冲突框 | 已修 |
| 5 | Excel/PPT 的编辑入口 0 处 `isComposing`/229 守卫，中文输入法下 Enter/Delete/方向键被吞 | 所有相关 keydown 补 IME 守卫 | 已修 |
| 6 | Word 缺 Windows 重做键 Ctrl+Y（文档 §1.1 要求） | 与 Excel 对齐 | 已修 |
| 7 | Excel 粘贴原样复制公式，`=C2*0.1` 下移仍指向 C2 | 新增 `translateFormula`，处理相对/绝对/混合与跨表引用 | 已修 |
| 8 | 工具栏「清空」只清活动单元格，Delete 键清整个选区 | 抽出 `clearSelection()` 三处共用、一次撤销 | 已修 |
| 9 | 撤销后一律标记未保存，演示不出「撤回到保存点应显示已保存」 | 记录保存基准并比较 | 已修（Word/Excel） |
| 10 | 三份文件 `aria-*`/`role=`/`tabindex` 全为 0，与 §8.2 的无障碍映射不符 | 最小可达性集：tablist/tab、aria-selected、aria-label、grid、focus-visible | 已修 |
| 11 | 无 `@media`、无窄窗收合，与 §1「窄窗合并到更多」不符 | `max-width:1180px` + 可用的「更多」浮层 | 已修 |
| 12 | PPT 存在两个全局 `keydown` 处理器，Ctrl+S 会触发两次保存 | 合并为一个（保留带 IME 守卫的处理器） | 已修 |
| 13 | 原型无只读/受保护/系统应用打开/备份恢复/草稿/错误态；Word 状态栏静态写「原格式保留」 | 本轮未处理 | 待办，见 §6 |

修复后的独立验证：三份文件 `node --check` 通过；`getElementById` 引用 88/74/76 条全部有定义；无 `<script src>`、无外部 URL（仅 SVG 命名空间）；令牌为 `#1e40af` / `#6aa6f8`；Excel 的引用换算抽出后单测 11 例全过（相对、绝对、混合、跨表、跨 Z→AA、字符串字面量不换算）；三份各只有 1 个 Ctrl+S 处理器。

## 5. §4.2「未改部件保留」实测

这个约束必须按引擎分别对待。 DOCX 用 `@betteroffice/docx@0.6.1` 运行时探针（`planning-notes.docx`，19 个部件）；PPTX 用 `@betteroffice/pptx@0.6.1` 运行时探针（`ppt-review.pptx`，27 个文件部件 + 19 个目录条目）；XLSX 走本仓库 Rust 宿主，按代码与既有测试核验（本机无 Rust 工具链）。

| 格式 | 路径 | 结果 |
| --- | --- | --- |
| DOCX | `repackDocx` 整包重存（无操作） | 15/19 字节一致；改写 `word/document.xml`、`word/header1.xml`、`word/footer1.xml`、`docProps/core.xml` |
| DOCX | `attemptSelectiveSave`（无改动） | 16/19 一致；仍改写页眉、页脚与 `core.xml` |
| DOCX | `attemptSelectiveSave`（有未跟踪改动 / 有结构变化） | 返回 `null`，调用方必须回退 |
| DOCX | `saveYrsDocx`（打开后立即保存） | 15/19 一致；`keptUnchanged` 为 `null` |
| DOCX | 连续两次 `saveYrsDocx` | 18/19 一致，唯一漂移是 `core.xml` 时间戳 |
| PPTX | `save()`（打开后立即保存） | **27/27 文件部件字节一致**；仅丢弃 19 个零长度目录条目 |
| PPTX | 连续两次 `save()` | 完全一致 |
| PPTX | 一次文本插入后 `save()` | **26/27**，仅 `ppt/slides/slide2.xml` 变化；`partSha256` 与源部件一致 |
| XLSX | 无编辑 | 直接返回原件字节（`workbook_copy.rs:117-122`） |
| XLSX | 有编辑 | 未改条目 `raw_copy_file` 原样复制；只重写授权部件；既有测试断言除授权部件外字节相等 |

根因已定位到具体差异位置：页眉部件被重新序列化并补齐 Word 2010 命名空间（+466 B），正文部件属性顺序被重排，`core.xml` 的 `dcterms:modified` 每次保存都改写为当前时刻。

结论与落点：(a) 「每个未改部件字节一致」在 DOCX 首次保存时不成立，AC-01 已改为「§4.2.1 授权清单之外的部件字节一致」，并要求逐项列出首次保存的受控例外；(b) DOCX 的 `core.xml` 时间戳与 XLSX 的 `calcPr`/`calcChain`/公式缓存重写都是必然发生的派生变动，已登记进 §4.2.1，否则验收项永远无法通过；(c) PPTX 的保持性按字面成立，只需在成员集比较里排除零长度目录条目；(d) 引擎自报不可依赖——DOCX 的 `keptUnchanged` 为 `null`，模块必须自带部件级摘要校验。探针与完整记录见 [结果记录](taoffice-research/spike-office-save/results-2026-11-29.md) 与 [XLSX 代码核验](taoffice-research/spike-office-save/xlsx-save-contract.md)。

## 6. 剩余待办

按影响排序，已分配的写进任务号：

1. **增强/兼容模式的量化门槛**（TASK-05/06）：文档允许逐文件、逐操作拒绝增强保存，但没有成功率目标；建议在 V-04 语料上先测一次「首次增强保存成功率」，再定门槛。
2. **Univer 不得成为第二数据源的验收项**（TASK-04）：DEC-02 把它写成发布条件，但 AC-03 没有对应步骤。
3. **只读/受保护/签名/超限/错误态的界面接入**（TASK-02/05/06）：状态与文案已在 §4.3.1、AC-09 与恢复原型 S5 里定义，仍需接进三个文档模块的查看器。
4. **撤销跨两套历史的规则**（TASK-02）：输入控件本地历史与文档历史的分界只在 §1.1 一句话，缺可执行规则与用例。
5. **键盘映射补全与 i18n**（TASK-08）：§1.1 只有 4 行按键表；新命令的本地化文案与术语表未登记。
6. **XLSX 探针的 CI 化**（TASK-04）：本轮 XLSX 只有代码核验与既有单元测试，没有本机运行；应在 CI 上扩展 `workbook_copy/tests.rs` 的 calcChain、公式缓存、无编辑与超限四类用例。

已完成（本轮）：PPTX 与 XLSX 的保持性核验；备份恢复与草稿恢复的状态图、对话框规格、AC-09/AC-10、§8.2 映射与恢复原型。

原型层面的遗留（不阻塞设计，但会在评审被问到）：

- 「更多」浮层只列按钮，不列 `select`，所以窄窗下 Excel 数字格式、Word 纸张方向等下拉仍不可达；被转发的命令如果依赖按钮位置打开锚定弹层（Excel 排序、PPT 文字颜色），弹层会定位到左上角。
- 保存基准在 420 ms 模拟保存成功时记录；这 420 ms 内继续编辑不会被计入基准。
- 保存中取消关闭确认框后，成功回调仍会执行并提示已保存。
- 公式换算只覆盖 A1 引用，R1C1、结构化表引用与定义名称不在模拟范围。

恢复原型（新增）的遗留：

- 对话框打开时遮罩覆盖顶部状态切换器，演示者需先 Esc 退出才能切状态；遮罩点击不关闭。
- 程序化聚焦在部分 WebView 上不触发 `:focus-visible` 描边，需先按一次 Tab。
- 草稿恢复成功后「恢复」按钮随即禁用，焦点可能回到 `body`，键盘用户下一步 Tab 的起点不在结果区。
- PPT 原型仍保留原型的 mock 冲突开关，属演示脚手架，不是产品行为。

## 7. 未验证项

- 三份原型只在静态层验证（语法、id 完整性、外部依赖、令牌、关键逻辑存在性），未在浏览器逐条点选；仓库未安装前端依赖。恢复原型另做同口径静态检查（5 个状态、80 个 id 引用、0 外部依赖）。
- 保存实测只用各格式一份样本、未做真实 Word/PowerPoint/WPS 重开，也未覆盖真实编辑后的视觉结果。
- XLSX 结论来自代码与既有单元测试，本机无 Rust 工具链，未执行 `cargo test`。
- 未复核 `@betteroffice/*` 的 CJK 字体许可细节：`fonts-cjk@0.5.0` 声明为 `(Apache-2.0 AND OFL-1.1)`，与文档通篇的 Apache-2.0 口径不同，签名资源清单需要单独登记 OFL 文本。
