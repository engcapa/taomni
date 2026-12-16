# 内置浏览器验收与验证计划

[主设计与决策](../desktop-browser-design.md#decisions) · [实施任务](../desktop-browser-design.md#tasks) · [HTML 迁移](html-migration.md)

**状态为设计交接，以下产品检查全部待执行。** 本轮只新增设计文档与图稿，未修改业务、用例、CI 或选择策略。没有运行产品、原生验证或构建新安装包。现有用例用于确定改前基线和回归范围，计划中的用例 ID、夹具、控件与命令需在开发时一起落地。

<a id="test-cases"></a>
## 1. 验收矩阵

除特别标明的能力差异外均面向 Windows、macOS、Linux 的桌面 Core。浏览器模式用来验证受信壳，系统 WebView、跨进程、输入法、窗口、磁盘、网络和权限要求相应平台的原生证据。

| 验收 ID | 触发条件与用户可见结果 | 任务 | 验证 |
|---|---|---|---|
| AC-01 | 无模块安装时从会话与 Explorer 之间的左栏入口、工具面板和菜单进入同一页组。切换后原会话、目录和侧栏宽度保留，没有双标签栏或插件提示。 | TASK-03 | V-01 |
| AC-02 | 输入网址和中文搜索词，正确区分、编码、导航和反馈错误。多页可独立操作、查找、缩放、固定和关闭，取消保留原页。 | TASK-03 | V-02 |
| AC-03 | 访问受控站和本地文件，外部内容不能调用壳或其他功能的权限，应用存储及不同 profile 隔离。受限运行时显示具体限制，其他功能可继续工作。 | TASK-01、TASK-02、TASK-06 | V-03、V-08 |
| AC-04 | 工具栏默认整组移出，右键可单页移出。并回和独立窗系统关闭不丢页。转移失败原窗可继续操作，无重复所有者。 | TASK-04 | V-04 |
| AC-05 | 有上次会话时重启，确认前对旧站零请求。确认后恢复活动页，其余按需加载，暂不恢复或明确丢弃均生效。 | TASK-02、TASK-04 | V-05 |
| AC-06 | 更改应用代理、浏览器专属代理和直连，网页、搜索和下载实际出口符合选择。失败停止并提示，无法保证路由时禁用相关访问。 | TASK-01、TASK-07 | V-06 |
| AC-07 | 下载任务跨切页、关页、切窗和重启可见。真实取消停止网络，续传正确校验资源与字节，失败不损坏旧文件。 | TASK-07 | V-07 |
| AC-08 | 开发时完整替换旧 HTML 实现。应用内预览统一进浏览器。脚本、联网、源码、设备、控制台、只读、冲突与恢复边界符合 [清单](html-migration.md)，其他格式和共享服务可用。 | TASK-06 | V-08 |
| AC-09 | 普通链接默认内置，可切换系统与单次改选，跨窗和重启生效。明确外部的授权、非网页动作、文件关联和邮件兼容路径保留。 | TASK-05、TASK-06 | V-09 |
| AC-10 | 网站允许的登录态和 30 天历史保存在本机，收藏可编辑保留。各项清理范围明确、可取消、失败可重试。备份不含站点资料、历史与下载日志。 | TASK-02、TASK-03 | V-10 |
| AC-11 | 两窗的控件、命令和导航支持纯键盘、IME、两主题、中英文及字号端点。网页不遮挡菜单、锁屏、确认和系统窗口按钮。 | TASK-03、TASK-04、TASK-05 | V-11 |
| AC-12 | 四个构建目标可构建，Core-only 无浏览器模块依赖。可核对升级、回退、签名组合和同条件安装包净增量，未用浏览器时无额外站点进程。 | TASK-01、TASK-08 | V-12 |

## 2. 改前基线和用例归属

以 `ffe01eb8376e91a1e6721d35e908de313ea1ba30` 的源码调研为起点。开发时记录实际 PR base、改前未提交差异和环境。高风险共享流程在改前取得基线结果，改后按相同输入、模式、机器条件对照。以真实操作、受影响的对象、网络记录和最终磁盘状态为断言。新引入的相邻退化随本功能修复。

| 既有覆盖与依赖 | 有意变化和保留断言 |
|---|---|
| [TC-WS-002](../../qa-ui-auto-tests/cases/TC-WS-002-primary-rail-modes-home-first.testcase.yaml)、`PrimaryNavigationRail.test.tsx` 的 `MODE_ORDER`、TC-EXPLORER-012、TC-UIC-008 | 描述和完整顺序一起更新为 Home、Workspaces、Sessions、Browser、Explorer、Tao Notepad、TaOffice、Tools，保留有序精确匹配。断言 Welcome、会话树、终端焦点、Explorer 单轨、Tooltip、折叠宽度不变。 |
| TC-WS-025、TC-WS-026、TC-WS-083、TC-MAC-001、TC-MAC-002、TC-MAC-003、TC-CALC-001、TC-CALC-003 | 新入口不挤占 Home、工具原选项、标题栏和 macOS 装饰。保留计算器未安装、已安装、快捷键和单窗语义。已签名模块路径另取原生证据。 |
| TC-FILE-OPEN-005、TC-FILE-OPEN-006、[TC-FILE-OPEN-009](../../qa-ui-auto-tests/cases/TC-FILE-OPEN-009-html-native-proxy-security.testcase.yaml)、TC-FILE-OPEN-010 | 改为定位浏览器本地标签和设置子项。保留设备尺寸、持久化、作者脚本开关、拒绝目录越界、代理观察、断连、伪造外链取消和 `HTML_QA IPC_GLOBAL undefined` 等隔离断言。保留 `crash-regression`。 |
| TC-FILE-OPEN-023、TC-FILE-OPEN-038、TC-FILE-OPEN-039、TC-FILE-OPEN-049 | Markdown 导出 HTML 定位新标签，保留 Word 分支、图片代理、图片查看与选择、draw.io 内容、附件去重和末次关闭清理。另测媒体流回环。保留 SFTP 重试拥有的分片。 |
| 文件打开、工作区、便笺、编辑器、终端、设置、旧版/新版 Mail、模块下载、手机远控 | 更新默认网页目的地及 HTML 预览断言。保留原文档脏状态、行列、终端 Control、邮件撰写、认证、模块包签名及安装根约束、远控窗标识和独立状态。 |

拟新增 `F-BROWSER-1` 和以下精确 ID。每个工作流在对应实现改动中创建 `qa-ui-auto-tests/cases/<id>-<slug>.testcase.yaml`，写入 `id / covers / fixtures / modes`，同步 [feature-list](../../qa-ui-auto-tests/feature-list.md)、[policy](../../qa-ui-auto-tests/ci/policy.yaml) 和 [dependencies](../../qa-ui-auto-tests/ci/dependencies.yaml)。每案使用独立 `reset_db`，避免将上一案的运行状态作为依赖。涉及旧功能时同时关联现有覆盖项，如 `F-FILEOPEN-1`、`F-EXPLORER-1`、`F-WS-1`。签名、权限或系统能力仅在其对应的原生案例声明，防止 Core-only 覆盖随模块用例被排除。

| 拟新增 ID 与内容 | modes | 额外夹具或观测 | 主要 UI 规则示例 |
|---|---|---|---|
| TC-BROWSER-001 入口与切换 | browser、native | 空模块目录、会话和工作区 | UI-PNL-03、UI-TAB-01、UI-TIP-02 |
| TC-BROWSER-002 地址、导航和多页 | browser、native | `browser_site`、搜索回显和导航事件 | UI-INP-06、UI-TAB-02、UI-TAB-05、UI-SRF-02 |
| TC-BROWSER-003 站点隔离与运行时 | native | 独立 profile、站点与引擎故障 | UI-FBK-03、UI-PAT-14 |
| TC-BROWSER-004 双窗切换 | browser、native | `browser_site`、转移失败、窗口观察 | UI-DND-05、UI-TAB-03、UI-WIN-02 |
| TC-BROWSER-005 重启恢复 | native | `browser_restart`、独立网络记录 | UI-FBK-03、UI-DST-01 |
| TC-BROWSER-006 代理与直连 | native | `browser_routes`、应用/自定义/系统代理和直连观测 | UI-FBK-03、UI-FRM-04、UI-PAT-12 |
| TC-BROWSER-007 下载状态及原生传输 | browser、native | `browser_downloads`、临时目录、受控源端 | UI-FBK-04、UI-PAT-09、UI-DLG-07、UI-OTH-03 |
| TC-BROWSER-008 本地 HTML 迁移 | browser、native | `file_open_files`、旧偏好与标签、临时副本 | UI-TAB-03、UI-DST-02、UI-DLG-04 |
| TC-BROWSER-009 应用链接和偏好 | browser、native | `browser_site`、系统 URL 处理器观测 | UI-MNU-08、UI-MNU-10、UI-OTH-04 |
| TC-BROWSER-010 资料与清除 | browser、native | `browser_profile`、可控时间、备份夹具 | UI-LST-07、UI-DLG-06、UI-DST-02 |
| TC-BROWSER-011 输入、菜单与视觉 | browser、native | 系统键盘、IME、主题和窗口矩阵 | UI-KEY-05、UI-WIN-01、UI-ZOOM-02、UI-I18N-04 |
| TC-BROWSER-012 配套 Mail 链接 | native | `mail_server`、`module_signed_mail_archive`、新旧兼容版本 | UI-MNU-01、UI-FOC-02 |

以上新夹具名为建议，实施时先复用现有能力，按 [用例编写指引](../../.agents/skills/qa-ui-auto/references/authoring.md) 注册缺失夹具与 runner 动作。每个桌面用例的 `ui_standard` 写入各需求规则的并集，按 [验证规范](../../.agents/skills/qa-ui-auto/references/ui-standard-verification.md) 逐项映射到具体步骤和业务结果。新增私有弹窗登记到 `qa-ui-auto-tests/fixtures/ui-contract-registry.yaml` 并生成对应覆盖。每项检查记录实际窗口、活动元素、输入来源、动作和结果。

## 3. 逐项执行与证据要求

以下 `browser-*` 是拟增稳定 testid，保留现有 `side-tab-*` 及语义相同的 `html-*`。browser 模式以同接口 stub 演练状态、取消、失效响应、错误和重试。native 模式使用真实 Tauri IPC、OS 输入及受控服务。独立原生网页视图没有壳 DOM 选择器，使用 OS 级视图定位、屏幕与焦点观测、站点回显、受控服务器计数、磁盘和进程生命周期相互印证。不给网页注入 QA 桥，不能用伪造成功事件替代原生结果。

### V-01 入口与原上下文 · AC-01 · TC-BROWSER-001

在空模块目录启动，打开终端并记录工作区、Explorer 目录和侧栏宽度。用鼠标和键盘依次进入 `side-tab-browser`、工具面板和工具菜单。断言顺序、仅一个 `browser-tab-strip`、一个 `browser-address`、本地新标签获焦、没有下载模块或安装提示。重复进入和双击保持页数。切回会话与 Explorer 核对原位置、焦点及宽度。留存前后窗口图、控件顺序和页组 ID。

### V-02 搜索与页面状态 · AC-02 · TC-BROWSER-002

1. 单元覆盖 §3.1 输入表、IPv6、端口、控制字符、自定义模板和百分号编码。IME 组合中按 Enter 不提交。提交「中文 + & 100%」时用受控 HTTPS 搜索模板核对唯一解码值，键入期间网络计数为零。非法协议和含凭据地址既不搜索也不导航。
2. 打开 A、B，依次经历跳转、锚点、History API、加载中停止、超时重试及迟到标题。核对地址、前进后退、草稿、标题、忙碌与错误。当前页查找命中、无结果、缩放、固定及切换后不影响另一页。
3. 触发有手势的新页与站点自发弹窗，核对前者仅新增一个标签，后者被阻断。保留表单同时取消离开或批量关闭，验证原值与各页次序。关闭活动、非活动及最后一页后分别检查后继和本地新标签。收集受控站点请求和导航前后结果。

### V-03 原生承载与权限 · AC-03 · TC-BROWSER-003

在主窗、独立窗、两个 profile 和手机远控对照环境打开受控页面。核验页面看不到应用 IPC、插件 API、初始化脚本、本地预览令牌和其他分区的测试标记。被拒绝的设备、外部协议、保留地址、非法重定向和证书错误不得产生特权效果。真实页面在授权范围内正常加载。模拟引擎退出后重试，检查其他页和壳可编辑。记录运行时版本、能力、隔离分区与权限结果。再验证缺失运行时和不支持独立持久存储时的准确提示及本地标签可用性。

### V-04 整组和单页 · AC-04 · TC-BROWSER-004

准备 A、B、C 三页，B 有表单及滚动位置。点 `browser-move-group`，核对活动页、顺序、输入、唯一归属和主窗原工作区。并回后右键移出 C，再把 B 移至另一窗。两窗独立导航，分别测试系统关闭、并回、最后一页和退出。覆盖创建失败、重复就绪、目标提前关、超时、源代次改变与迟到事件。支持活迁移的平台核对原输入和站点请求数不变。须重载时取消应原样保留，授权后只重载安全 GET。留存两窗内容、焦点和操作时序，确认无重复加载、空白残窗或多重任务。

### V-05 确认恢复前零访问 · AC-05 · TC-BROWSER-005

生成两窗三站、不同顺序和固定标记，另含未提交草稿、POST、已关闭页、带凭据回调及暂停的下载。分别正常退出和异常中止。**在下一次启动进程前**开始按唯一站名记录解析、源站、图标、代理、后台请求和下载连接。依次停留在主界面、进入浏览器、点「暂不恢复」、退出重启。核对旧站计数始终为零，待恢复集仍在。

经「更多」双击 `browser-restore-session`，检查当前窗只出现一组去重结果、上次活动页先访问、其他站到选中才出现第一条记录。POST、认证和已关闭页不重放，下载仍暂停。再覆盖恢复前主动新开页、损坏记录、未知 schema、部分站点失败和丢弃。保留每一步屏幕、时间边界、网络计数与脱敏检查点版本。

### V-06 出口与失败处理 · AC-06 · TC-BROWSER-006

分别设置应用代理 A、浏览器代理 B、系统及环境代理 C、显式直连，轮流访问受控 HTTP、HTTPS、子资源、重定向、WebSocket、搜索和下载。对照代理、DNS、源端和应用错误核验实际去向及首个连接。直连时各代理无请求。代理关闭、凭据不可读、会话无效和路由切换期间不得意外直连。分别测试更改前取消和确认、后台页面、新窗口、正在下载及重启后的选择。恢复代理后用户点击重试才成功。另设本地 HTML 专属代理，验证互不覆盖。按引擎版本保留网络去向表、取消时间和错误码。

### V-07 传输、原子替换和恢复 · AC-07 · TC-BROWSER-007

- 同源资源分别用点击与链接另存触发。文件选择器取消不写盘，同名覆盖拒绝保留原文件。使用已知长度和未知长度的慢响应，核对连接、已收字节、百分比或不确定进度、校验及最终状态。关页、移窗、重开面板仍为同一任务，实际网络和磁盘均无重复流。
- 在连接、读取和写入阶段取消，源端观察连接关闭、分片停止增长。另一次暂停并退出，重启不自行下载，点继续按有效长度发起请求。验证相同强 ETag 的 206、错误起点、错误总长、200、416、短读、编码改变和校验不符。需重下时先提示，不能向错位内容追加。
- 采用已知字节和 SHA-256、旧目标文件、磁盘不足和发布中断夹具。失败保留旧成品并允许重试。成功后只存在一个匹配摘要的结果，无自动执行。测试登录过期、一次性 POST 和无法接管的下载，禁止偷换请求或绕开任务列表。保存脱敏请求、任务时序、文件长度及摘要。browser 模式只断言状态投影与用户决定。

### V-08 HTML 原能力和删除证明 · AC-03、AC-08 · TC-BROWSER-008

从 Explorer、工作区、旧恢复记录、Markdown 导出分别打开 HTML/HTM，另在配套 SFTP、邮件案例中检查同名不同身份的副本，核对每次只有一个正确的本地标签。确认旧标签启动不执行脚本、缩略图无活动请求、源文件编辑意图仍进原编辑器。切换 `html-mode-split`、`html-device-mobile`、平板与桌面，检查 390/768/自适应宽度及缩放，执行保存冲突、只读、取消和成功刷新，核对磁盘编码、BOM、换行、控制台清空及回退历史。

复用 §2 的四个原 HTML 案例和 `html_network_test`。风险点包括目录越界、符号链接及 Windows junction、跨标签旧令牌、作者脚本禁用、伪造确认、一次授权与撤销、在途请求取消、切窗失效和重开离线。观测 [html_preview_observation.py](../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/html_preview_observation.py) 所需信号与独立服务记录。复测 draw.io、媒体和 Markdown 图片。留存旧命令与引用静态清单、旧调用被拒、实际展示和文件结果。只看到界面换名不能通过。

### V-09 默认和一次性链接 · AC-09 · TC-BROWSER-009、TC-BROWSER-012

主窗与分离窗逐一激活 §3.4 各来源的普通链接。首次默认内置。通过 `browser-link-target` 改为系统并重启，复核同一受控目标被系统处理一次。右键与 Shift+F10 双向改选各一次，再普通点击验证默认值未变。覆盖设置写入失败、旧目标消失、系统打开被拒和内部接管超时，失败不得同时触发另一条路径。记录唯一请求 ID、实际窗口和隔离测试环境的系统 URL 处理器回执。

另测备份授权仍走外部、`mailto:` 和撰写保持原行为、相对文件和终端路径正常。确认本地 HTML 先确认、取消无请求。新旧 Mail 组合单独使用可信签名包真实安装，观察邮件正文点击、菜单以及旧版外部行为。仅加载邮件时不主动开链接。恢复测试环境原处理器设置。

### V-10 隐私、保留期限和备份 · AC-10 · TC-BROWSER-010

在受控站分别设置持久、会话、过期和撤销的登录状态，手动重访并比较两个 profile。验证受支持平台仅保留站点允许持久化的状态，缺能力时提前提示。制造标题相似的书签和时间边界样本，在 30 天前后核对历史、联想和分页，含程序连续运行、跨时区、时钟变动和重启。收藏仍在，失败导航和敏感参数无隐式记录。

取消清理时原数据完整，分别删除单条、清历史、清恢复集、清网站及删下载记录，核对互不误删。清网站后重访须重新登录。清理部分失败可重试，迟到事件不可回填。备份后检查实际条目与解包数据库，恢复到空 profile，只带入允许的收藏与偏好，旧站点标记、登录态、历史、恢复、日志和成品均未带入。使用专用合成标记，证据不含实际敏感值。

### V-11 桌面输入与显示 · AC-11 · TC-BROWSER-011

按 [主设计 §3.3](../desktop-browser-design.md#behavior) 对主窗和独立窗记录命令、平台键位、有效绑定、接收窗口、焦点对象、菜单 accelerator 与可见结果。用真实 OS 输入各测一次，再用 WebView 事件单独核对分发。验证中英文组合输入、AltGr、重复键、普通编辑、撤销、终端 Control 信号、菜单与原生命令去重。Esc 逐层关闭并核验真实活动元素，危险操作默认取消，切窗后旧确认不作用于新对象。

检查最小窗与图稿尺寸、深浅主题、字号两端、中英文、缩放复位、长地址、满标签、DPI 和多显示器。网页与右键菜单、Tooltip、设置、锁屏相交时核对实际像素、点击和焦点。Windows 独立检查系统按钮及缩放，macOS 按 [矩阵](../../.agents/skills/qa-ui-auto/references/macos-ui-compatibility.md) 确认 AppKit、红绿灯、辅助点按和保留快捷键，Linux 分别覆盖 X11、Wayland 与输入法。留存焦点、尺寸、实测对比度、原生控件结果和截图。

### V-12 构建、兼容与体积 · AC-12 · TASK-01、TASK-08

基线和候选分别记录 SHA、工具链、依赖锁、架构、配置、压缩方式、签名状态、产物路径及 SHA-256。按 Windows x64、macOS arm64/x64、Linux x64 分别对比同格式的发布压缩包、安装后应用和前端分块，报告每项前后 bytes、净差及百分比。签名与压缩参数不同须单列，不用不同格式或前端 gzip 代替安装包。查明平台依赖、符号和资源变动造成的差值。§2 的 1–5 MiB 仅用于规划。

对比冷启动至进入工作台、首次访问浏览器、三页两窗、关闭及退出的进程、内存与耗时，区分系统 WebView 共享进程和新增站点实例。核对未打开时无额外浏览器初始化、Core-only 干净安装无需插件、旧版升级保留设置、回退不误删文件、完整配置下 Mail 和模块下载不受损。保留构建产物和实测表，不预填推算值。

## 4. 执行层级与结果记录

1. **开发阶段本地检查**　先跑改动模块的单元与契约，稳定后集中构建。按 Node 22、pnpm 10、Rust 1.94+ 环境执行。以下是落地后的参考命令，新增文件路径按最终实现调整。所有真实网络、安装、跨进程、浏览器交互及原生场景经 GitHub 工作流执行。

```bash
pnpm exec vitest run src/lib/browser src/components/browser src/lib/openFile src/components/sidebar/__tests__/PrimaryNavigationRail.test.tsx
pnpm test:tools
pnpm check:refactor
pnpm build
pnpm exec vite build --config src-tauri/plugins/mail/vite.config.ts
(
  cd src-tauri || exit 1
  cargo fmt -- --check
  cargo test --lib browser
  cargo test --lib viewer
)
```

2. **提交之后、评审之前**　另查未提交差异。控件变更时在提交前运行 `python -m qa_ui_auto.gen_testid_catalog` 更新目录，提交后核对目录并按真实 PR base 检查已提交改动，审计目录并规划精确 ID。下列选择展示新增案例，实际补入 §2 的所有受影响案例。计划与静态审计只证明选择和契约状态。

```bash
export PYTHONPATH=.agents/skills/qa-ui-auto/scripts
python -m qa_ui_auto.gen_testid_catalog --check
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py --base origin/main --head HEAD
python -m qa_ui_auto.audit --gate
python -m qa_ui_auto.ci plan --scope selected --case-ids TC-BROWSER-001,TC-BROWSER-002,TC-BROWSER-003,TC-BROWSER-004,TC-BROWSER-005,TC-BROWSER-006,TC-BROWSER-007,TC-BROWSER-008,TC-BROWSER-009,TC-BROWSER-010,TC-BROWSER-011,TC-BROWSER-012 --native-release
```

3. **托管验证**　使用 [Platforms](../../.github/workflows/qa-ui-auto-platforms.yml) 和 [执行说明](../../qa-ui-auto-tests/ci/README.md)。设置 `scope=selected`、精确 `case_ids`、`modes=browser,native`、`native_release=true`，运行受影响案例、完整 `ui-contract` 和 [crash-regression](../../qa-ui-auto-tests/ci/crash-regressions.md)。若启用 `exact_cases=true` 排除默认套件须另跑。使用匹配 SHA 的 `com.taomni.app.qa`、一次性数据、独立应用目录，每个环境的 native 串行。PR 排除的 `signed-*` 和依赖者通过相同源码可信调度补齐。模块发布按同 SHA 执行 core-only 和 full 两配置回归，full native 提供 `first_release_run`。
4. **当前端与其他平台**　设计环境为 Linux Mint 22.3 x86_64。原生验证先在托管 Linux 环境完成 V-01 进入、V-02 受控站、V-04 双窗、V-06/07 代理下载、V-05 重启、V-08 本地文件及其余边界，再在 Windows 与 macOS 复用同样场景和各端差异步骤。记录实际 runner、系统、架构、显示协议及引擎版本，Linux 结果不外推到其他平台。
5. **证据收尾**　每个分片完成后下载，逐项核对 `selection.json`、`ci-summary.json`、分片 `summary.json`、`runner_receipt.json` 的 SHA、用例摘要、模式、平台、runner、构建和通过数。逐 AC/V 填写时间、输入、实际业务结果、证据路径、失败、跳过、未执行及能力缺口。崩溃回归同时断言内容、生命周期与 `assert_no_runtime_errors`。保留失败证据，修复后按最新匹配结果复验。缺失、过期或跳过的必需检查不能算通过。

**本轮实际证据**　仅有工程源码、配置、既有案例和历史分块大小的静态调研，以及可编辑交互示意图。V-01 至 V-12、全部拟新增案例和三端真机结果均待实现后记录。
