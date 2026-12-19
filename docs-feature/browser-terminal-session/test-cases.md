# 浏览器、终端与会话的验收用例

<a id="test-cases"></a>

[返回设计和任务](../browser-terminal-session-design.md) · [界面图 v1](desktop-v1.drawio.png) · [正式用例目录](../../qa-ui-auto-tests/cases/) · [托管运行说明](../../qa-ui-auto-tests/ci/README.md)

**全部实现后用例待执行。** 这里的 YAML 是设计交接稿，`review: pending`，保留可复用步骤、动作编号、结果检查点和 UI 规则。实施者须把它们与本文的扩展场景一起落入正式目录。草稿不在 runner 发现目录，不会给当前产品增加 CI 失败，也没有运行回执。后续如 ID 被占用，实施时同时更新映射和引用。

## 1. 基线和接入清单

基线 `82e4ea6bc`，Windows。需求确认阶段用 Node 22.22.0、pnpm 10.30.1 对下方 7 份现有前端测试执行两批，共 155 个测试通过。Rust 1.96.0 的 4 个筛选测试通过，证实原实现明确阻止手势下方法未知的新窗口，且新配置默认 app。使用内存 xterm 行样本调用当前 viewportLinks 与 normalizeLocalStartCwd 复现 V-08 中标记的错误。未用原生界面复现用户机器上的“完全无提示”，也未执行 Linux/macOS 对照。原行为通过旧测试不能证明修复，实施时先保留基线，再添加失败断言。

| 稿件 → 正式目录同名文件 | 模式 | 负责人、已知缺口 |
|---|---|---|
| [TC-BROWSER-018](cases/TC-BROWSER-018-native-new-window-links.testcase.yaml) | native | TASK-02/03。WebKit 的普通链接和禁止弹窗回归。 |
| [TC-BROWSER-021](../../qa-ui-auto-tests/cases/TC-BROWSER-021-windows-managed-popups.testcase.yaml) | Windows native | TASK-02/03。WebView2 原生接管、表单、授权回调、允许与撤销。 |
| [TC-BROWSER-019](cases/TC-BROWSER-019-entry-proxy-defaults.testcase.yaml) | browser | TASK-04 汇入 01。复用现有设置和导航，依赖新图标与默认值。原生路由另走 006。 |
| [TC-TERM-LINKS-001](cases/TC-TERM-LINKS-001-search-remote.testcase.yaml) | browser、native | TASK-06。依赖新搜索和行控件，使用 ssh_posix_required 与 file_open_entries。 |
| [TC-TERM-LINKS-002](cases/TC-TERM-LINKS-002-native-local-open.testcase.yaml) | native | TASK-06。依赖本地 PTY、file_open_files、文件筛选与指定行打开。 |
| [TC-TERM-LINKS-003](cases/TC-TERM-LINKS-003-native-space-retry.testcase.yaml) | native | TASK-05/06。含空格文件先缺失后由 host_write_file 恢复。另需覆盖无引号 Windows 输出。 |
| [TC-SESSION-CREATE-001](cases/TC-SESSION-CREATE-001-open-here.testcase.yaml) | browser、native | TASK-07/08。新按钮 session-create-open，补偏好读回及连接稳定后的断言。 |
| [TC-SESSION-CREATE-002](cases/TC-SESSION-CREATE-002-detached-reattach.testcase.yaml) | native | TASK-08。新按钮 session-create-detached，使用真实窗口与 PTY。 |

### 共用准备和清理

1. 每个 case 从 reset_db 的独立 profile 启动。native 使用同 SHA 的 `com.taomni.app.qa`，同环境串行。Windows x64 用 WebView2，Linux x64 用 WebKitGTK/X11，macOS 使用 WKWebView，记录 runner 实际架构、系统版本、引擎和构建 hash。macOS 的 AppKit 菜单与窗口按 OS 验证。Wayland 没有相应输入能力时单列缺口，不能拿 X11 代替。
2. 只启用各 YAML 所列夹具，等待服务监听、受控站点 manifest、终端 ready 和必要的 Vault 解锁。使用专用账号及 CI 环境变量，禁止生产共享、个人配置和明文凭据截图。所有文件使用本次 report root 下的临时目录。各子场景另起干净状态或显式恢复原状态。
3. 新 testid 由对应任务实现。弹窗使用 `terminal-links-search`、`terminal-links-filter-{all,file,directory,url,path}`、`terminal-links-row`、`terminal-links-open`、`terminal-links-copy`、`terminal-links-more`、`terminal-links-copy-all`、`terminal-links-no-match`、`terminal-links-retry`。行通过 data-kind、可见名称和父目录消歧，不用数组下标区分。保留原 `terminal-links-dialog`、`terminal-links-close`、`data-terminal-target` 和路径 title 兼容选择器。筛掉的行不保留在查询集合中。会话沿用 session-new、session-editor、session-save、session-open-new-window，另加表中两个按钮。
4. 预期失败须同时检查未发生的副作用，再恢复并验证能继续工作。每例收尾检查 assert_no_runtime_errors、窗口/进程归属、文件及源端收据。关闭新窗口、标签、连接和代理监听，恢复代理及剪贴板测试环境，清理仅限本轮临时资源。保留脱敏报告及失败证据。
5. 使用现有 `browser_site_click`、`assert_site_requests`、`terminal_input`、`switch_window` 等真实动词。不得用注入脚本、直接调用 handler、模拟原生回执或任意等待替代用户路径。下文写明的扩展步骤由实施者补入对应 case，需要新夹具或 runner 能力时同步补 schema、注册和工具测试。

## 2. 浏览器

### V-01 · AC-01、09 · TASK-01 · browser + native

在 019 检查侧轨 AppWindow 和 Globe。扩展 [TC-BROWSER-001](../../qa-ui-auto-tests/cases/TC-BROWSER-001-browser-entry-and-mode-switch.testcase.yaml) 的导航路径。

1. 初始显示名称和隐藏名称各一次。比较会话、语言及浏览器的实际轮廓、tooltip 和可访问名称。点击语言选择中英文，当前浏览器组和标签总数不变。
2. 从侧轨进入浏览器，加载 /a，切回会话，从 ToolsPanel 和主菜单再次进入，重复点击。始终是同一组、一个 /a 页面，焦点回所属窗口。已分离时应聚焦原窗口，主窗口不凭空新建组。macOS 原生走 AppKit，browser 走渲染菜单。
3. 新建 Browser 协议，核对图标，再检查站点 favicon、地址栏 HTTP 警示、自定义图标未变。附浅深主题和折叠/展开图。仅断言 CSS 类不足以完成视觉检查。

### V-02 · AC-02 · TASK-02/03 · native 必须

Windows 运行 021，macOS 和 Linux 运行 018。TASK-02 在 [browser_pages.py](../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_pages.py) 和 [browser_site.py](../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/fixtures/browser_site.py) 增加受控页及 click_targets。固定按钮位置、防缓存，记录首个请求及方法，不记录表单值。加载 /new-window，标题 Source Window。每轮使用新日志，排除 favicon 和预取；仅统计目标端点。

| native_target | 页面行为 | 验收 |
|---|---|---|
| same | 同页锚点至 /same-page | Same Page，标签数 1，后退仍是 Source Window。 |
| blank | 普通 `target="_blank"` 指向 /new-destination | New Destination，就绪且激活，来源可切回。目标 GET 总数 1，响应端确认新页没有可用 opener。 |
| post | 跨窗 POST 至 /new-post | Windows 目标只收到一次 POST，响应标题证明隐藏字段完整。WebKit 给出提示，目标请求为零。 |
| timer | 点击后延迟至用户激活失效再发起脚本窗口至 /new-timer | 等夹具记录实际发起尝试后检查 popup-blocked，同意前目标请求为零、标签数不变。不得在定时器运行前提前判过。 |

用 `browser-site-clicks.jsonl` 核对一次真实指针投递，保存 origin/proxy 请求日志和来源/目标截屏。增加有 query、hash、相对地址、同站 cookie 和跨站目标的变体，核对目标可见地址、页面标题、原页输入保留、实际 cookie 作用域。主组和已分离组各操作一次。点击后关闭来源或迁移分组、路由切换时终止待决操作，其他窗口标签数不变。目标返回失败后重试，不产生第二个标签。

### V-03 · AC-03、09 · TASK-04 · browser + Rust

019 在无网页运行时完成默认值、跟随、专属编辑取消、焦点和恢复默认检查。再用 `src/components/settings/BrowserSettingsPanel.test.tsx`、`src/stubs/commands/browserStubState.ts` 对应 stub 测试补充：

1. 断言 none、localHtml 为 app/block、设置未修改。切换 custom，填写 B，测试并保存，关闭重开显示已配置。切换 app 再切回，B 仍在，应用代理 A 未写入 B。验证修改标记。
2. 编辑 B 后取消，选择继续编辑再选择放弃。草稿保留后丢弃，读回仍为 B。模拟写失败和 revision 冲突，旧响应不能覆盖新值，修正后重试。恢复默认先取消再确认，检查主网络 none 和本地 HTML 自身默认值。
3. 在 `src-tauri/src/browser/{store,preferences}.rs` 单测覆盖新库、旧表带 app 列默认但无行、旧库有效 app/custom/none（含 revision=0）、重复 init、恢复旧备份、损坏字段和高版本拒写。验证 row、revision、custom 引用和 local_html。只修改默认值相关的旧正例，不弱化损坏和版本保护。

### V-04 · AC-02 · TASK-03 · 单测 + browser + native

- Rust 在 `platform/windows/admission.rs`、`platform/decide_tests.rs`、`browser/tests/session.rs` 增加已证实链接、未知方法、缺手势、POST、重定向、受限协议、保留地址、重复事件、旧文档和来源销毁。已有 unknown-method 反例仍须通过。测试重复回调只消费一次、临时控制器和 deferral 正常释放。
- 扩展 [TC-BROWSER-002](../../qa-ui-auto-tests/cases/TC-BROWSER-002-address-navigation-and-multitab.testcase.yaml)，保留 /popup 和同页历史。browser 补 `src/stubs/commands/browserStubEngine.ts` 的可点击模拟页以验证通知可见、键盘切回、关闭与重试。无法判断方法不误报为表单。通知出现后切换另一标签再操作，仍只针对来源页。测试 `BrowserNotice.test.tsx`。不得把模拟点击当作 WebView2 证据。
- Windows 021 检查表单提交、命名窗口、opener 回调、脚本关闭和来源焦点，计数覆盖授权前、授权后和用户在设置中撤销授权后的新请求。外部应用协议不允许永久授权，取消时不建标签。018 保留 WebKit 的严格脚本和表单拦截断言。
- [TC-BROWSER-022](../../qa-ui-auto-tests/cases/TC-BROWSER-022-popup-once.testcase.yaml) 同时在 browser 和 Windows native 执行，验证单次授权不自动放行第二个请求。单测检查重复点击和失败提示。普通 blank 失败始终计失败。


### V-05 · AC-03 · TASK-04 · native 路由和重启

扩展 [TC-BROWSER-006](../../qa-ui-auto-tests/cases/TC-BROWSER-006-native-proxy-routes.testcase.yaml)，保留 browser_site、browser_system_proxy、流、WebSocket 和失败重试断言。使用独立 origin、应用 A、专属 B、系统/环境 C 的监听记录。新默认下旧例“改坏应用代理就阻断网页”需要**先显式选择 app**。

1. 新配置先配置有效应用代理 A，浏览器不操作代理。访问带唯一 tag 的 probe-page、搜索受控模板、打开子页和下载。origin 记录 direct，A/B/C 均为 0。改变 A，旧直连流保持。
2. 选择 app，确认生效后访问新 tag。源端 via=app，A 有请求，B/C 为 0。使 A 不可达，原流按策略终止，显示代理错误。失败目标没有 direct；恢复 A 后手动重试成功。
3. 选择 custom，保存 B。访问新 tag 并改变 A，仍经 B。禁用 B、锁定凭据或模拟无效会话，检查没有 A/C/direct 回退。修复后仅显式重试恢复。
4. 有在途下载及需离页确认的标签时切换 none，取消应保持路由、页面和任务，确认后重建、暂停、按原任务恢复，字节与摘要一致。重启同 profile，分别读回三种模式并实测首个请求。另核对本地 HTML 专属配置不被网页切换覆盖。
5. 保留 TC-BROWSER-005/007/008/009 的重启、下载、本地 HTML、链接偏好。下载实际路由和错误时网络无直连以源端收据为准，设置页读值不够。

## 3. 终端

### V-06 · AC-04、05 · TASK-06 · browser + native

使用 TERM-LINKS-001 和 [TC-PANELS-003](../../qa-ui-auto-tests/cases/TC-PANELS-003-ssh.testcase.yaml)。先确认专用 POSIX SSH/SFTP 服务、QA_POSIX_SSH_PASSWORD 和远程夹具可用。

1. 打开两条 SSH 连接，A 和 B 各有同名不同内容的 remote.txt。A 重复输出同一目标，打开弹窗，输入不命中的文本、Esc 清空，再大小写混合搜索，命中一行。Enter 后只在 A 的 SFTP 高亮正确文件，B 不变，本地不出现查看器。保留原 case 的展开、收起、再次定位断言，将两处直接单击行改成点击行内打开按钮。
2. 输出远程目录、相对路径、~、大小写不同的文件和远端 file URI。验证文件与目录在原会话解析，远端 file URI 不触发本机打开。断连后点击，错误可见，恢复原连接或重新识别才允许继续，禁止改用 B。
3. 组件测试通过延迟结果模拟：打开 A 后关闭弹窗，另开 B，再交付 A 的 stat/reveal 成功和错误。B 的列表、焦点、选择和错误均不变。关闭后的请求不继续打开文件。保留实际 SFTP 选中断言。

### V-07 · AC-04、05 · TASK-06 · native + 组件

1. TERM-LINKS-002 核对真实 PTY 的 cwd、文件筛选、别名合并、查看器内容、磁盘 SHA 与返回后原终端输出。再从工作区终端打开 `src/sample.ts:1:8`，校验正确工作区和行列，重复激活复用同文档。普通终端与工作区分别记录结果。
2. 输出同 basename 不同父目录、目录有无尾斜杠、存在的无扩展文件和含点目录。通过父路径搜索、点击目录、更多 → 在新标签中打开、文件 → 打开所在目录。逐步检查真实 Explorer 当前路径、标签数量和文件选中身份。元数据纠正类型后保持操作对象。对未知路径仅在主动校验后分组。
3. 在 `browser_site` 上输出带括号、query 与 fragment 的 URL。扩展 TC-BROWSER-009，分别设置默认内部和系统目标，再用行菜单强制相反目标。验证内部页地址、标签数量，外部通过隔离 QA 系统处理器收据验证 URI 和次数。取消和失败不静默跳到另一端。保留 xterm 选区、Ctrl/Cmd 点击和右键链接菜单测试。
4. 搜索过滤到两条，单行复制与复制全部各一次，独立读 OS 剪贴板，检查值、换行、顺序、行列、已过滤项排除。拒绝剪贴板时弹窗仍可用。空匹配、无候选和全为待确认各检查提示、按钮禁用及关闭。真实 URL 和凭据不得写入测试报告。

### V-08 · AC-04、05 · TASK-05/06 · Windows 重点

下表写入 `src/components/terminal/panel/viewportLinks.test.ts` 和拟新增 `ViewportLinksDialog.test.tsx`。用内存 buffer 明确 viewportY、rows、isWrapped 和 cwd。保留 `src/lib/filePathLinks.test.ts`、`terminalCwd.test.ts`、`webLinks.test.ts` 既有断言。默认 cwd 为 `C:\work`，不同输入用换行分隔。

| 样本 | 基线 | 修复后精确断言 |
|---|---|---|
| `C:\work\Report.md`、`c:/work/Report.md`、`C:/work/Report.md` | 2 项 | 1 项，出现 3 次，展示首次拼写，打开真实 Report.md。 |
| `C:\work\src`、`C:/work/src/`、`.\src` | 3 项 | 1 项，打开当前卷的 src 目录。 |
| `C:\Program Files\Taomni\notes.txt` 及双引号版本 | 无引号时拆成错误的两项 | 合并为 1 项，拒绝 C:\Program 和 cwd 下 Files 片段。 |
| `\\server\share\docs\a.txt` | 识别后 Windows 校验得到 null | 打开参数仍为有效 UNC，未点击不发网络请求。 |
| `C:\work\app.ts(24,2)`、`app.ts:24:2`、`app.ts#L25C3` | 圆括号位置丢失 | 两个位置，24:2 合并，25:3 保留，位置从 1 开始。 |
| `https://example.org/docs/Windows_(OS)` | 末尾右括号被删除 | 完整保留平衡括号。另测外包圆括号、中文句号、端口、百分号编码、签名 query 顺序和 hash。 |
| `file:///C:/work/%E4%B8%AD%20A.txt`、`/C:/work/中 A.txt`、`/c/work/中 A.txt` | 待测 | 可证明 Windows 映射时为同一文件，解码一次。位置、路径大小写、扩展名前后的空格分别验证。 |
| `C:\work\A` 与 `D:\work\A`，远端 /tmp/A 与 /tmp/a | 待测 | 分别 2 项。不同盘和 POSIX 大小写不能合并。 |
| 软换行中间含空格、硬换行、视口上/下截断、旧 scrollback | 仅部分已有单测 | 只拼同一可见逻辑行，不跨硬换行、不引入历史内容或打开截断目标。 |
| 用户信息 URL、javascript、data、命令参数、PowerShell 提示符、设备路径、无 cwd 的相对路径 | 待测 | 不能生成可打开的误命中，无 shell 执行、远程探测或凭据回显。 |

**原生复核**。先跑 TERM-LINKS-003，文件不存在时点击打开，确认未产生查看器、搜索词保留，使用 host_write_file 在同目录恢复并重试，读回 recovered-42。随后用以下独立变体补足解析层不能证明的部分。

- Windows 的 PowerShell、cmd、Git Bash 分别通过真实 shell 进入本轮目录。准备 `QA 示例/notes.txt` 和同名干扰文件，内容分别为 expected-42 与 wrong-42。由夹具脚本逐行输出完整带空格的绝对路径、引号版本、大小写和正反斜杠别名。终端只输入脚本名，避免命令回显中的正确引号路径掩盖无引号缺陷。先单独输出无引号版本，断言列表只有完整目标，再重复输出并断言仍一行。打开后全文为 expected-42，干扰文件无读写副作用。缩窄终端制造软换行后重测。
- WSL 在已知发行版中输出 /mnt/盘符 路径与无映射路径。前者只打开对应测试卷，后者提示限制且保留复制。UNC 只用经批准的临时测试共享，无访问前先看服务器日志，主动打开后核对目标内容。拒绝权限、断开、恢复后重试。不存在共享或发行版时记录未验证，不访问名为 server 的示例主机。Windows 专属步骤按托管能力独立安排，不让 Linux/macOS 走假 Windows 分支。
- Linux/macOS 原生使用本机临时目录，测试中文、空格、大小写、符号链接、无权限和已删除文件。权限错误须保留原行与重试。权限恢复后打开同一个目标。单测验证长缓冲只读取可视行，无无界 stat 和重复打开。

### V-09 · AC-04、06 · TASK-06 · 保留行为

- 用 [TC-EXPLORER-005](../../qa-ui-auto-tests/cases/TC-EXPLORER-005-native-entries-clipboard.testcase.yaml) 的本地终端复核已有两项，核对中英文原文、相对顺序和条件。无标签时先点第一项，目录 X 标签数 1；回终端再次点第一项仍是同一 ID；点第二项变成两个 ID，原标签路径不变。SSH 和不适用的命令终端不凭空新增这两项。保留原剪贴板和重启断言。
- 在 `src/lib/explorer/{terminalExplorer,openExplorer}.test.ts` 保留 forceNew、别名、无 cwd 和并发检查。菜单显示后变更 cwd 再激活，使用最新值。弹窗已显示后切换目录仍用旧快照。WorkspaceSessionPane 与 TerminalDockPanel 走各自原入口。
- 修改 [ui-contract-registry.yaml](../../qa-ui-auto-tests/fixtures/ui-contract-registry.yaml) 的 terminal-links 初始控件为 terminal-links-search，保留尾部关闭和返回 terminal-input，重新生成 TC-UIC-DLG-terminal-links。原 TC-FILE-OPEN-011 的 Ctrl/Cmd 点击、真实查看器、磁盘字节及 PTY 生命周期必须保留。

## 4. 会话与跨功能检查

### V-10 · AC-07、08 · TASK-07/08 · browser + native

按 SESSION-CREATE-001 新建 Shell。补充以下断言以避开自动分离发生前的短暂主窗标签。

1. 仅创建后，树中一条记录、零连接。再次新建时勾选长期新窗口，点击创建并打开。等待启动稳定，native 在主窗 PTY 输出唯一标识并检查仍在主窗，无子窗接管。重开编辑器确认偏好仍为 true。关闭后从树正常连接，应按偏好分离。browser 只检查渲染器目标和保存值。
2. 从新标签菜单与指定分组再建，检查父目录、预选协议、标题和保存对象一致。取消、模板、另存为代理、编辑保存均不派发新连接。编辑既有会话看不到两个新增按钮。
3. 扩展 TC-SESSION-CAP-001。逐一切换 SSH、Shell、SFTP、RDP、VNC、MySQL、Redis、Browser、File、Mail、Proxy、对象存储。对照 sessionCapabilities，不能分离的协议隐藏独立窗口按钮。通过“创建并打开”抽验文件、代理测试和浏览器入口，不能落入空白终端。

### V-11 · AC-08 · TASK-08 · native

按 SESSION-CREATE-002 在长期偏好为 false 时一键分离。通过 switch_window 进入真实子窗，执行命令，并回再执行。检查源窗不残留同一连接的可操作副本。保存前后 PTY 身份或进程标记一致，不能只凭回放文本判断。切回并重新打开编辑器确认偏好仍 false，再从树打开应留主窗。使用 TC-SESSION-BOOK-003 保留原有快捷键分离并回。

补 SSH 密码、带跳板的 SSH、SFTP、数据库和 RDP/VNC 分离变体。需要对应可用服务、模块和凭据。分别验证原协议内容、正确远端身份、单一连接、子窗主题及语言、关闭或并回时的所有权。注入窗口创建失败时主标签可操作，重试不新建第二条会话或第二个连接。记录主窗与子窗标识、重新连接次数及关窗结果。不支持的服务标为缺口。

### V-12 · AC-07、08 · TASK-07/08 · 异常与并发

在 `src/components/session/SessionEditor.test.tsx` 的 cases、拟新增 `src/layouts/main/sessionCreateIntent.test.ts`、现有 `useBookmarkWindows.test.tsx` 和 sessionStore 邻近单测使用可控 Promise 实现下表。通过 TC-003、TC-128、TC-SESSION-BOOK-001 和新建用例补用户路径。SSH 测试只用 CI 的隔离服务。

| 输入和操作 | 必须观察到的结果 |
|---|---|
| 必填主机为空，分别点击两个按钮；修正后取消 | 定位错误，未写入、未连接，取消后无新条目。 |
| 保存期间双击、依次点不同动作并按保存快捷键 | 仅第一次有效，按钮等待，只有一个 UUID、一份凭据、一次提交和一次对应打开。 |
| Vault 锁定或保存拒绝，解锁后重试 | 保留表单，不提前打开，不复制敏感值到错误和日志。成功后单条记录。 |
| saveSession 成功，listSessions 或 listSessionGroups 失败 | 显示已保存但未刷新。重试只读回同 ID，写入次数仍为 1，最终目标正确。 |
| 保存完成后取消密码或跳板认证，再正常连接另一个会话 | 首条记录保留，原打开意图释放。后续连接按自身偏好，队列不阻塞。 |
| A 请求独立窗口，B 请求主窗，期间切换活动标签，先完成 B，再交付 A 的延迟结果 | 各自只处理请求绑定的 tabId。若真实队列串行，用组件延迟事件测试交错和过期结果；同一 sessionId 两次请求仍需区分。 |
| 并回、重复成功通知、关闭后迟到的 PTY ready、StrictMode 重挂载 | 不再次分离、不复活已关窗口、订阅回到基线。普通批量连接和启动自动连接不受影响。 |

### V-13 · AC-09 · TASK-09 · 所有视图

使用设计图的宽度、SessionEditor 最小 600 × 400 布局、应用允许最小窗口及常规窗口。中英文、明暗主题、设置字号两端逐项核对文字、分组计数、错误行、悬停/选中/焦点、按钮、溢出、滚动和遮挡。保留同状态截图与前景/实际背景对比检查。用真实 IME 及原生按键补 WebView 事件检查。

| 上下文 | Windows / Linux | macOS | 预期和加速键 |
|---|---|---|---|
| 搜索框 | ↑↓、Enter、Esc | 同左 | 不新增全局菜单加速键。输入焦点留在搜索框，选中后只打开一次，Esc 先清词。组词中均留给输入法。 |
| 列表与更多菜单 | Ctrl+C、Shift+F10、Tab、Esc | Cmd+C、Shift+F10、Tab、Esc | 选中行复制，文本框只复制选区。子菜单先关闭，焦点逐层返回。原生 Edit/Copy 与渲染器不重复。 |
| 会话表单 | Ctrl+S、Ctrl+Enter、Alt+T | Cmd+S、Cmd+Enter、Option+T | 既有保存只执行仅创建或编辑保存，测试连接不保存。核验 AppKit Save 与当前宿主分发一次，两个新动作无全局加速键。 |
| 按钮、嵌套确认、终端 | Enter、Space、Esc、Ctrl+C | 同左 | 按钮只触发自身，Esc 只作用顶层；关闭后回到正确窗口。终端收到 Control 信号，宿主不抢占。 |

## 5. 实施阶段执行与证据

以下命令用于正式接入后的实现分支，在仓库根目录 PowerShell 运行。开发者先确认原断言基线，再加入失败用例。除了下列既有文件，按变更执行新增测试和相邻调用者测试。

```powershell
pnpm exec vitest run src/components/terminal/panel/viewportLinks.test.ts src/lib/filePathLinks.test.ts src/lib/terminalCwd.test.ts src/lib/explorer/openExplorer.test.ts src/lib/explorer/terminalExplorer.test.ts src/components/settings/BrowserSettingsPanel.test.tsx src/components/session/SessionEditor.test.tsx
Push-Location src-tauri
cargo test --lib -- gesture_does_not_turn_unknown_new_window_method_into_get missing_or_unknown_new_window_method_is_blocked_not_guessed_get new_window_requests_only_gesture_get_links_and_blocks_post_and_openers browser::preferences::tests::defaults_match_the_contract
cargo fmt -- --check
Pop-Location
pnpm check:refactor
pnpm build
```

正式 case 移入 `qa-ui-auto-tests/cases/` 前检查步骤编号、真实 testid、fixtures、modes、covers 和 ui_standard。补齐所有扩展场景，复核后才把 pending 改为 reviewed。同步 [feature-list](../../qa-ui-auto-tests/feature-list.md)、[policy](../../qa-ui-auto-tests/ci/policy.yaml)、[dependencies](../../qa-ui-auto-tests/ci/dependencies.yaml)。保留旧 ID 和依赖，给新增 case 注册精确 ID 和所需能力。生成的终端对话框 case 不直接手改。

```powershell
$env:PYTHONPATH = ".agents/skills/qa-ui-auto/scripts"
python -m qa_ui_auto.ui_contract_gen
python -m qa_ui_auto.gen_testid_catalog
# 生成结果随产品与用例提交后，以实际 PR base 替换 origin/main
python .agents/skills/qa-ui-auto/scripts/qa_ui_auto/dev_contract.py --base origin/main --head HEAD
python -m qa_ui_auto.audit --gate
$ids = "TC-BROWSER-018,TC-BROWSER-019,TC-TERM-LINKS-001,TC-TERM-LINKS-002,TC-TERM-LINKS-003,TC-SESSION-CREATE-001,TC-SESSION-CREATE-002"
$ids += ",TC-BROWSER-001,TC-BROWSER-002,TC-BROWSER-003,TC-BROWSER-004,TC-BROWSER-005,TC-BROWSER-006,TC-BROWSER-007,TC-BROWSER-008,TC-BROWSER-009"
$ids += ",TC-PANELS-003,TC-EXPLORER-005,TC-FILE-OPEN-011,TC-UIC-DLG-terminal-links,TC-003,TC-128,TC-SESSION-CAP-001,TC-SESSION-BOOK-001,TC-SESSION-BOOK-003"
python -m qa_ui_auto.ci plan --scope selected --case-ids $ids --native-release
```

检查实际 diff 中新增场景并扩展上述 ID 清单。browser/native 仅通过 GitHub 运行，以下为正式用例已经提交并推送到获授权的实现分支后使用的示例。设计分支不派发这些任务。

```powershell
$ref = git branch --show-current
gh workflow run qa-ui-auto-platforms.yml --ref $ref -f scope=selected -f platforms=windows,linux,macos -f modes=browser,native -f case_ids=$ids -f native_release=true
```

核对 selection.json 含受影响项、完整 ui-contract 及 crash-regression（browser/native，native 匹配 release binary）。若工作流未自动加入则单独补跑。PR 计划排除的 signed-* 或其依赖按同 SHA 可信派发补齐。优先获取 Windows 018 的改前失败和改后通过对照。原生功能只对实际有证据的平台给结论。

每个 shard 下载后对照 selection.json、summary.json、runner_receipt.json 和 ci-summary.json。回填 V ID、case、平台/架构、模式、SHA、构建与 case 摘要、runner、断言步骤、原始证据路径、通过/失败/跳过/未运行及能力缺口。保留第一次失败和修复后对应重跑。未执行、过时或缺失的必要检查不可判通过。图稿、schema 校验、测试计划和编译均不能替代运行结果。
