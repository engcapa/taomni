# qa-ui-auto：Windows 辅助进程弹窗、抢前台修复设计

**结论：在创建进程时处理窗口，不在窗口出现后抢回焦点。** 最先修 `background_job.py` 的两次独立启动，以及 `host_clipboard.py` 和 `folder_dialog.py` 两个共享入口。只给 PowerShell 加参数，既管不到 WMI 创建的 `cmd.exe`，也管不到监控任务反复启动的 `gh`。

- 来源：用户反馈部分测试脚本在 Windows 启动新进程时会弹出 PowerShell 并覆盖正在操作的界面。没有指定启动命令、case、窗口 PID 或频率。
- 基线：2027-01-01，`feat/qa-tools`，`35772ac59cd84e93e94af78339b0ac42d40f2660`，分析前工作树干净。当前环境 Windows 11 Pro 10.0.26300 x64、Python 3.12.13。
- 当前进度见[本机实施与验证记录](#win11-results)。§1–2 记录改前分析，§3–5 保留方案和验收条件。用户指定本轮仅在本机 Windows 11 验证，未调度 GitHub Actions。
- 下文脚本路径相对 [`.agents/skills/qa-ui-auto/scripts/`](../.agents/skills/qa-ui-auto/scripts/)，`Q/` 代表该目录下的 `qa_ui_auto/`。行号按上述基线。

## 1. 先按弹窗时机判断来源

| 观察时机 | 实际调用链及证据 | 如何区分 |
|---|---|---|
| 启动长任务时闪一下，或有窗口跟着任务一直存在 | [后台任务约定](../.agents/skills/qa-ui-auto/SKILL.md)及 [CI 本地监控入口](../qa-ui-auto-tests/ci/README.md) → `background_job.py:262` `_cmd_start` → `:103` `_start_windows`。Python 在 `:114` 起 `powershell.exe`；它调用 `Win32_Process.Create`，由 WMI 另起 `cmd.exe /d /s /c …job.json.cmd`，再由 `:81` 的 `call` 执行任务。 | PowerShell 短命，只返回启动结果；状态文件里的 PID 是 **WMI 返回的 wrapper PID**，不是 PowerShell PID。前者退出后仍可有后者的控制台。启动一次、停一次分别观察，`stop` 还会在 `:230` 起 `taskkill`；`status`/`wait` 轮询的是 Win32 句柄和日志，不会每次启动 PowerShell。 |
| 仅在本机收取远端 CI 报告时周期性闪窗 | `ci_live_monitor.py:19,77`、`ci_live_shards.py:246` 轮询；`GitHubArtifacts._read:51`、`download:88` 直接起 `gh api`。默认等待间隔 15 秒，部分状态检查间隔 60 秒，还有分页、下载和重试。 | 此循环没有逐轮执行 PowerShell。先区分启动 monitor 的 WMI 链、周期性的 `gh` 和外部调用方。远端 runner 中的剪贴板、RDP 或诊断进程不会直接在本机桌面显示。 |
| 粘贴前连续闪窗，复制断言等待时反复闪窗 | `Q/native_steps.py:1330` → `Q/fill_paste.py:70–83` 已聚焦并全选 → `Q/host_clipboard.py:23–49` 写入、读回各起一次 PowerShell → `Q/native_paste.py:341–345` 第三次才发送 `Ctrl+V`。`Q/rdp_steps.py:566,628` 的剪贴板断言未命中时等 0.3 秒再读。 | 只有第三次已经设 `CREATE_NO_WINDOW`。写入和读回位于选区建立后、按键之前，影响实际输入目标的风险最高。普通 `fill` 不走此分支；browser 的 `fill_paste.browser` 使用浏览器剪贴板，不走这对 PowerShell。 |
| 选择文件或目录时弹出额外黑窗 | `Q/file_dialog.py:66–77` 与 `Q/folder_dialog.py:141–152` 都经 `folder_dialog.run_picker:28–38` 启动 `pwsh -File folder_dialog_windows.ps1`。 | 真正的选择器属于被测应用，应可见；辅助它的 `pwsh` 不应显示控制台。修共同调用点，不改两套选择/取消流程。 |
| 特定 fixture、失败截图、安装或模块观察时 | 见下表。`Q/native_diagnostics.py:61,86–125` 仅在 `GITHUB_ACTIONS=true` 的 Windows 失败采集分支连续调三次 `pwsh`。 | 不把受 hosted 条件限制的代码当成本机必现原因。若显示的是 QA 应用本身而非控制台，先核对是否为显式原生输入步骤。 |

**成因与确定性。** 控制台程序通常继承父控制台；没有可继承控制台、或启动由另外的创建者完成时，默认创建方式可能出现新的可见控制台。`capture_output=True`、管道或日志重定向只改变标准流；`-NoProfile` 不加载配置，`-NonInteractive` 禁止交互提示，均不控制建窗。Windows 可能让新窗口获得前台，导致按键落错位置或遮住截图；这不等于脚本设置了永久置顶。是否真的显示、哪个 HWND 获得前台取决于启动宿主、控制台宿主和会话，不能从参数缺失推出每次都闪窗。

**相反例。** `Q/native_paste.py:101–129,226,344` 已无控制台，但会主动激活已核验的 QA 窗口，`Q/browser_windows_input.py:32–58` 也有正常的前台要求。`Q/rdp_helpers/mstsc.py:87–104` 明确以正常显示方式启动真实客户端。这些行为和辅助控制台意外抢焦点是两个问题。修复不承诺在同一桌面上一边做其他操作一边安全运行真实键鼠测试，后者仍应在隔离的 hosted 桌面串行运行。

## 2. 静态范围和改前基线

对脚本目录的 610 个非 `test_*.py` Python 文件做 AST 扫描，按可执行文件名/路径字面量找入口，沿变量和共享函数追到实际 `subprocess` 行，人工去重再核实参数。**21 个文件、27 处可启动 PowerShell 的调用点，25 处未显式要求无窗口，2 处已处理。** 口径为代码位置，不是运行次数；不计 WMI 创建的第二层、脚本内部另起的命令、交互 PTY 文本及独立 runbook。

| 优先级 | 实际启动位置（行号） | 未处理数 / 约束 |
|---|---|---|
| 首批：任务入口 | `background_job.py:114` | 1；另有独立的 WMI wrapper、停止命令和 monitor。 |
| 首批：常用 native 操作 | `Q/host_clipboard.py:25`、`Q/folder_dialog.py:30` | 2；同时覆盖读写、轮询、文件与目录选择。 |
| 按功能迁移：观察 | `Q/fixtures/explorer_index_probe.py:49`、`Q/native_diagnostics.py:120`、`Q/module_vnc_key_observation.py:32`、`Q/sockscap_windows_observation.py:27`、`Q/html_origin_linux.py:74` | 5；后两种模块进程观察使用 `check_output`（VNC 和 SocksCap），会重试；文件名含 `linux` 的 origin helper 也有 Windows 分支，但当前 YAML 未直接调用 `native_linux_html_origin`。 |
| 按功能迁移：RDP | `Q/fixtures/rdp_audio_required.py:140,162,170`、`rdp_baseline_required.py:46,177`、`system_rdp_running.py:49`（均在 `Q/fixtures/`），`Q/rdp_steps.py:329,390,481`、`Q/rdp_helpers/mstsc.py:233,324` | 11；区分环境准备、截图、诊断、恢复和可见测试目标。 |
| 按功能迁移：服务与安装验证 | `ci_services.py:36`（`powershell:46` 传入）、`installed_core_resources_desktop.py:83`、`installed_desktop_mode_lease.py:23`、`installed_windows_mfa.py:53`、`installed_windows_store.py:16`、`Q/legacy_install.py:16` | 6；`installed_desktop_upgrade.py:43`、`installed_windows_host_security.py:16` 复用 `legacy_install.command`。同一个入口还可执行安装器，不能一概隐藏。 |
| 已保护，保留对照 | `Q/native_paste.py:345`、`Q/browser_windows_target.py:69` | 0；已有 `0x08000000`，无需为统一写法先改这两处。 |

递归读取 `qa-ui-auto-tests/cases/**/*.testcase.yaml` 共 1,459 份。按 `modes`、`native_support(case, "Windows")`、`policy.yaml`、skip 与无额外 opt-in 凭据过滤，顶层步骤直接命中 `fill(method=paste)`、`host_clipboard`、`native_file_dialog`、`native_folder_dialog` 的用例分别为 **91、19、85、4**，去重 **149**。不含间接调用，不代表 149 例已执行或必然弹窗。

本轮在仓库根用 `PYTHONPATH=.agents/skills/qa-ui-auto/scripts`、`python -B` 执行两组 `unittest`，另用 Python audit hook 拒绝真实 `subprocess.Popen`、`os.system`、`os.startfile` 和 `socket.connect`。结果：

- 保留行为基线 **63 + 10 = 73 项通过，0 失败、0 错误、0 跳过**，清单见 V-01。模拟的网络失败、重试及下载输出不是真实 GitHub 操作。
- 用 `unittest.mock` 截获 `subprocess.run`，不执行命令。`_start_windows` 解析模拟 PID 成功，但 PowerShell 没有 `creationflags/startupinfo`，CIM 参数没有 `ProcessStartupInformation`；`_stop`、`gh` 查询和下载、`run_picker`、诊断也未设窗口参数。`observe_fixture_anchor` 对照有无窗口标志。
- 以模拟 WebDriver 走 `_do_fill(method="paste")`，三次调用的 `CREATE_NO_WINDOW` 依次为 **否、否、是**；`_do_host_clipboard` 返回两次旧值再返回目标值，三次均为**否**。这证明原实现缺少创建约束，并非真实弹窗次数、桌面失焦或修复通过证据。

## 3. 修复方案与不变量

### 3.1 Python 启动策略

新增 `Q/console_process.py`，只依赖标准库，提供 `console_kwargs(*, creationflags: int = 0) -> ConsoleOptions`，由明确属于后台控制台工具的调用方传 `**console_kwargs()` 给 `run`、`check_output` 或 `Popen`。只计算创建选项，不重写 `argv`、不启动进程、不记录命令内容。

- Windows：在平台分支内取 `subprocess.CREATE_NO_WINDOW`，与已有兼容 flags 按位或。已有 `CREATE_NEW_CONSOLE` 或 `DETACHED_PROCESS` 会令此标志失效，冲突时拒绝并要求调用方单独分类，不静默清除原标志。已有 kwargs 先合并，避免重复传 `creationflags`。非 Windows 返回空映射，不在 import 时访问 Windows 常量。测试模拟平台时同时提供对应常量。
- 仍由原调用方控制标准流、超时、异常、清理与输出解析。无输入的后台启动器可定向 `stdin=DEVNULL`；不在共享选项中硬塞 `stdin`，会破坏剪贴板和安装 UIA 的 `input=` / 管道。保留 `-STA`、`powershell.exe` 与 `pwsh` 的现有选择、UTF-8/二进制、代理环境和目录传参。
- 不做全局 monkey patch，不用 `shell=True`，不改系统默认终端、焦点策略或 `pythonw.exe` 启动约定。不靠 `-WindowStyle Hidden` 作为 Python 直接启动的唯一措施：解释器处理参数时控制台可能已出现。不查找、隐藏或关闭其他任务的窗口，不事后强制恢复前台。

### 3.2 `background_job.py` 必须处理两个创建者

1. `_start_windows` 外层 `subprocess.run` 用上述选项。保留 `-NoProfile -NonInteractive`、`QA_BG_CMD`、`QA_BG_CWD`、输出捕获和错误返回。
2. 在**原有** `Invoke-CimMethod` 脚本里构造下列内存对象，传给 `Win32_Process.Create`，只控制 WMI 打开的 `cmd.exe`。示意片段，非已执行代码：

   ```powershell
   $startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ShowWindow=[uint16]0}
   $p = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
       CommandLine = $env:QA_BG_CMD
       CurrentDirectory = $env:QA_BG_CWD
       ProcessStartupInformation = $startup
   }
   ```

   `ShowWindow=0` 是启动时请求 `SW_HIDE`，允许 wrapper 使用隐藏控制台；验收看**无可见窗口和无辅助进程前台事件**，不是要求没有 `conhost` 进程。不要假定 Python 的创建标志可以穿过 WMI，也不要把 Win32 全部创建标志都当成 WMI 已明列支持的选项。保持 `$ErrorActionPreference='Stop'`、`ReturnValue` 检查及只输出 wrapper PID；不因创建失败回退到可见启动或二次启动。
3. `_stop` 的 `taskkill` 同样加无窗口选项，不改变 `/PID … /T /F`、等待和状态判断。`status`、`wait` 无需启动新 shell。不改 `.cmd` 引号、`call`、`.job.json`、`log_start`、`EXITCODE=`、环境覆盖和旧状态兼容性。
4. 同批覆盖 `ci_live_shards.py:51,88` 的 `gh`，保持 ETag、分页、304、二进制下载、错误脱敏及 `request_timeout`（[共享调用方](../.github/actions/qa-wait-artifact/wait_artifact.py) 有总 deadline）。`ci_collect.py:113` 是独立聚合下载，不是本地轮询；如同批接入，保持文件流、摘要校验及失败重试。

**DEC-01（agent 自决）**：保留 WMI 分离。`d9fc57ec2` 和 `background_job.py:1–16` 记录了调用宿主等待整棵树导致常驻任务阻塞的历史；普通 `Popen` 或 `Start-Process` 不能仅靠无窗口标志替代这项契约。关联 AC-01/02、TASK-02、V-02/03。

### 3.3 高频助手及后续迁移

- `host_clipboard._run`、`folder_dialog.run_picker` 在实际 `subprocess.run` 处接入。不调整剪贴板读回、轮询频率、选择器所有权、并行点击与异常日志。`native_paste` 的原始编辑器、进程和受信按键校验不变。`native_diagnostics` 仍然只做有界、尽力采集，不掩盖主失败。
- 按 §2 分组处理其余 PowerShell。`ci_services.powershell` 可通过原 `command(**kwargs)` 透传；`legacy_install.command` 只给元数据/脚本调用显式选用，默认安装器行为不变。`html_origin_linux.py` 的导入限定在 Windows 分支，保留 Linux `python -I` 直接执行脚本的路径。`rdp_steps.py` 已超 800 行，提取截图或诊断职责到 `Q/rdp_helpers/`，不要增长或压缩大文件。
- 单独检查 `ci_services.py:366`、`ci_windows_posix_ssh.py:46,93` 的嵌套 `Start-Process`：父进程参数不保证控制独立子进程。若实测是它们创建了可见控制台，只在这些非交互命令的创建处选用适用的隐藏启动方式，保留身份、profile、等待、日志和 PID。不得隐藏授权提示、改变安全设置或把真实 UI 换成模拟结果。
- `test_background_job.py:24` 的测试启动器、`test_verification_selection.py:69–70`、`test_folder_receiver_windows.py:32` 也会真正创建子进程，若执行这些契约，同样区分测试驱动和被测对象。`tauri_webdriver.py:283,332` 的 driver/清理、`ci_execute.py:127,140`、`native_build.py`、`Q/provenance.py:21` 的 CLI，以及 `qa-ui-auto-tests/native/` 下的独立脚本不计入上述 25 处。若事件指向它们，按实际 owner 补对应入口，不全局重写 `subprocess` 或浏览器 worker。

**DEC-02（agent 自决）**：以辅助控制台为边界。保留 QA 主窗、系统文件/目录对话框、真实 `mstsc`、RDP 可视目标、应用内 PTY 命令和显式交互的 `.bat` 入口。`Q/mobile_cookie_probe.py:14` 是发送给 PTY 的文本，不是 Python 启动点。不改 React、Rust、IPC、产品配置、产品焦点或快捷键行为，无新 UX/依赖选型。关联 AC-03/04/05、TASK-03/04、V-04/05。

依据：[Python subprocess](https://docs.python.org/3/library/subprocess.html#subprocess.CREATE_NO_WINDOW) · [Win32 创建标志及互斥条件](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags) · [Win32_Process.Create](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/create-method-in-class-win32-process) · [Win32_ProcessStartup](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-processstartup) · [SW_HIDE](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindow) · [New-CimInstance -ClientOnly](https://learn.microsoft.com/en-us/powershell/module/cimcmdlets/new-ciminstance?view=powershell-5.1)。

## 4. 验收与交接

| 验收 | 必须观察到的结果 | 任务 / 验证 |
|---|---|---|
| AC-01 后台运行 | Windows 从有/无可继承控制台的父进程发起任务、监控和停止；零辅助控制台闪现、零辅助进程抢前台，受控前台窗口全程不失焦。 | TASK-01/02/04；V-02/03 |
| AC-02 生命周期 | 常驻任务不阻塞启动，wrapper PID、工作目录和环境正确，日志持续追加，失败码、超时、重启和停止整棵自有进程树保持原语义；轮询与下载结果不变。 | TASK-02/04；V-01/02/03 |
| AC-03 原生输入 | 剪贴板写入、读回、重试及选择器助手无额外控制台；真实编辑器收到唯一受信按键，内容、文件落盘、取消和恢复均正确。 | TASK-03/04；V-01/02/04 |
| AC-04 专用脚本 | `run` 和 `check_output` 均受保护。保留目标 GUI、进程归属、失败诊断、权限边界、清理和日志，不把失败或缺少能力算作通过。 | TASK-03/04；V-02/05 |
| AC-05 兼容 | 非 Windows 不加 Windows 专用 kwargs，POSIX 分离、macOS 和 Linux 原有输入/选择器路径可用。 | TASK-02/03/04；V-01/05 |

1. **TASK-01，基线和区分性回归**：可立即开始。工具测试维护者先按 V-02 写针对真实调用方的 mock 契约，按 V-03 在隔离 Windows 上采集改前事件，分别记录启动瞬间、wrapper 生命周期、轮询和 native 操作。确认实际归属再扩大到表外入口。
2. **TASK-02，后台启动与收证**：依赖 TASK-01 的参数基线。由一处维护共享选项、`background_job.py` 和 `ci_live_shards.py`，按 §3.1–3.2 完成，先独立验证 V-01/02/03；仅监控远端 CI 时这一批最优先。
3. **TASK-03，native 助手**：共享选项接口确定后按 §3.3 先迁移剪贴板和选择器，再分组迁移观察、RDP、服务与安装脚本。每组保留原调用约束并通过对应 V-02/04/05。涉及额外创建者的条件性改动依赖其实际事件证据。
4. **TASK-04，集成验证**：测试基础设施维护者接入 Windows contracts，核验 V-03/04 和实际迁移组的 V-05，在最终同一 SHA 汇总结果及缺口。无需为纯工具新增产品 YAML；本设计不改用户工作流、产品 native 边界或控件，新增断言应直接覆盖启动器，既有 YAML 保护消费者。若后续改变产品工作流，另同步 case、policy、dependencies 与 feature-list。

<a id="test-cases"></a>
## 5. 验证设计

### V-01 保留行为单元基线（本轮已执行；实现后复跑）

仓库根、Git Bash、已装 QA Python 依赖。以下为两批测试的等价合并选择，仅模拟外部边界。本轮实际通过 `unittest.defaultTestLoader.loadTestsFromNames` 分两批运行，另加上述禁止真实外部调用的保护。不要把完整 `test_background_job` 或完整 `test_folder_dialog` 当作本地纯单测，里面有真实跨进程测试。

```bash
PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -B -m unittest \
  test_background_job.BackgroundJobRestartTests.test_wait_supports_state_written_before_log_offsets \
  test_ci_live_monitor test_fill_paste test_host_clipboard test_windows_editor_input \
  test_browser_windows_target test_native_diagnostics \
  test_folder_dialog.FolderDialogContracts.test_windows_uses_the_available_powershell_7_runtime \
  test_folder_dialog.FolderDialogContracts.test_helper_timeout_preserves_its_last_os_stage \
  test_folder_dialog.FolderDialogContracts.test_file_picker_timeout_retains_the_log_for_the_failed_native_step \
  test_native_isolation.NativeIsolationTest.test_windows_failed_delete_stops_only_owned_tree_before_restarting \
  test_native_isolation.NativeIsolationTest.test_windows_tree_cleanup_failure_is_observable_and_retriable \
  test_qa_wait_artifact.WaitArtifactTests.test_gh_nonzero_304_is_cached_per_page_and_retry_does_not_lose_pages \
  test_qa_wait_artifact.WaitArtifactTests.test_batch_ignores_expired_downloads_and_rechecks_after_sign_success \
  test_ci_collect_archives.CollectTests.test_exact_original_files_and_missing_evidence_survive_aggregate_staging \
  test_browser_windows_input.BrowserInputTests.test_foreground_activation_releases_both_queues_before_dispatch \
  test_browser_windows_input.BrowserInputTests.test_foreground_refusal_aborts_without_pointer_or_keyboard_input \
  test_mstsc_process
```

### V-02 原缺陷参数回归（`test_console_process.py`）

在同一环境执行 `python -B -m unittest test_console_process`（先设置上述 `PYTHONPATH`）。只 mock `subprocess` 和 OS/WebDriver 边界，不 mock 掉被测 helper。

- `test_wmi_and_launcher_are_independently_quiet`：含空格的 wrapper 和 cwd，模拟 PID；分别断言 Python 的创建标志、CIM 里有带类型的 `ShowWindow=0` 且传入创建参数、PID 与目录未串位。非零退出/缺 PID 要失败且不重试。模拟停止检查原 PID、整树参数和无窗口标志。改前外层与 WMI 两项均不满足。
- `test_monitor_reads_and_downloads_without_console`：模拟两页、304、下载、失败，断言每次 `gh` 创建参数和返回的实际内容、超时与失败分类。保留共享下载消费者；不读真实账户。
- `test_paste_and_retry_use_quiet_helpers`：重做 §2 中的完整粘贴与两次旧值重试。改前分别为 `否/否/是` 和 `否/否/否`，改后均为 `是/是/是`；读回错时不得发键。`test_picker_and_observers_keep_protocols`：两类 chooser 要保留 JSON、UTF-8、超时日志；覆盖 `check_output`、诊断三次超时和安装 UIA `input=`。保留 GUI 启动对照。
- `test_platform_and_flag_contract`：Windows 兼容标志合并及冲突拒绝；Linux/macOS 无附加选项、模块可导入。新增入口检查按实际发起函数而非文本匹配；脚本名由变量提供、`**kwargs` 透传和重复轮询均需检查。

### V-03 Windows 真实窗口及生命周期

常规 CI 入口位于 [qa-ui-auto-entry.yml](../.github/workflows/qa-ui-auto-entry.yml#L569) 的 Windows `operation == 'contracts'`。通过 `QA_WINDOWS_CONSOLE_E2E=1` 和 `test_background_job.load_tests` 加载当前检出版本的单元测试及桌面测试，输出脱敏证据至 `qa-contract-output/`。真实剪贴板写入与清空仅在可丢弃的 GitHub 托管桌面执行。本机探针仅读取可用剪贴板格式，见文末。

1. 使用 `windows-2025` x64 的交互会话，参照 `ci_desktop.py:536–550` 检查非 Session 0、可打开输入桌面和有效显示。用测试专属前台窗口作为参照，先确认它确实持有焦点；分别用正常控制台父进程、无附着控制台的测试父进程发起同一调用。后者在测试进程内直接调用 CLI `main`，避免创建测试驱动自身的控制台污染结果。
2. 启动前注册独立线程的 [WinEvent 观察](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook)，事件循环覆盖 `EVENT_OBJECT_SHOW` 的顶层窗口和 `EVENT_SYSTEM_FOREGROUND`，辅以窗口枚举和前台采样。用一次自有可见窗口的显示、激活、关闭做阳性对照，重置前台后再计数。缺少桌面、hook、对照或事件归属时标为证据不足，不能只比较前后截图或最终焦点。
3. 每个阶段单独运行：先直接调用 `host_clipboard.set_text/get_text` 读写一次性 Unicode 测试值；再 `background_job.start` 启动短命令、常驻任务和有子进程的任务；再用受控测试替身模拟 `gh` 连续查询与下载，最后 `stop`。记录相对时间、阶段、PID/父 PID、会话、HWND、窗口类、可见性与前台变化。关联 WMI 返回 PID 及 wrapper 子树；控制台也可能由 `conhost`、`OpenConsole` 或 Windows Terminal 承载，不能只按 PowerShell PID、标题或进程是否存在判断。后台阶段参照窗口失焦即失败或调查，不允许末尾夺回焦点来抵消。
4. 同环境对照基线与候选。基线若未复现，保留 V-02 的参数失败证据，核对默认终端宿主、调用者是否已附着控制台、是否其实由外层工具在 Python 入口前创建窗口。需匹配 Windows 11 默认终端时，使用获准的隔离 Windows 11 交互 runner 经 GitHub 复测；Server runner 的结果不替代此项。候选要求没有相关可见控制台/前台切换，且所有预期命令真正完成。
5. 复核 60 秒常驻任务的 `start` 小于既有 20 秒上限、`status --tail` 可读、`wait` 透传退出码 3、超时返回 2、整树停止、同一路径重启不吃旧成功标记、环境覆盖正确。`finally` 解除 hook、清理本轮进程/临时数据。仅在可丢弃桌面使用合成剪贴板内容；不上传包含环境变量的 `.cmd`、完整命令行、凭据或剪贴板正文。

### V-04 真实 native 消费者

仓库根可先做静态选择，**不是执行证据**：

```bash
PYTHONPATH=.agents/skills/qa-ui-auto/scripts python -m qa_ui_auto.ci plan \
  --scope selected --platforms windows --modes native \
  --case-ids TC-BV2-OFFLINE-PASTE-001,TC-BV2-OFFLINE-PICK-002,TC-WS-022,TC-155
```

按 [CI 手册](../qa-ui-auto-tests/ci/README.md) 在包含候选 runner 及工作流的版本手动调度 `qa-ui-auto-platforms.yml`，`scope=selected`、`head` 为完整候选 SHA、`platforms=windows`、`modes=native`，沿用上述 `case_ids`。仅按需用 `exact_cases=true` 且 `features/tags` 为空；不以此替代其他必需套件。用匹配的 `com.taomni.app.qa` 和 WebView2，隔离数据，每台串行。四例已在 policy 注册。保留原 YAML 全部断言，另用 V-03 观察器分阶段排查辅助控制台，此时**允许被测窗口或其对话框**正常激活。

| 现有 case / fixture | 动作和可观察结果 |
|---|---|
| `TC-BV2-OFFLINE-PASTE-001`，`reset_db, file_open_files` | 在 Explorer 文本编辑器和离线 HTML 源码各粘贴一次；`fill-paste.jsonl`、`native-paste.jsonl` 保留读回与受信按键，检查中文、末尾换行、保存前磁盘未变、保存后精确字节及重开内容。 |
| `TC-BV2-OFFLINE-PICK-002`，同上 | 通过 `html-open-file` 取消、选错文本、再选 HTML；真实选择器可操作，提示与恢复路径正确，三个文件摘要不变，检查 `native-file-dialogs.jsonl`。 |
| `TC-WS-022`，`reset_db, platform_workspace_root` | `workspace-fs-modal-browse` 取消保持原输入，再选择 `src`，确认后才挂载；可见 `index.ts`，重载后仍在，检查 `native-folder-dialogs.jsonl`。 |
| `TC-155`，`reset_db, ssh_required` | 使用 hosted 一次性 SSH 服务；通过终端选择并复制，独立读取 `QA-LEFT-GUTTER` 等预期文本。保留实际剪贴板断言和输入隔离，不以模拟命令替代。 |

### V-05 分组回归与平台兼容

- 迁移 Windows 观察器时，`TC-EXPLORER-016` 验证索引提供者、查找结果及 `index-probe.json`；`TC-MODULES-055`、`TC-MODULES-085` 使用各自签名包和一次性 fixture，验证 helper 归属、运行与禁用清理。未被 YAML 调用的 origin helper 仅做直接契约测试，不把 `TC-FILE-OPEN-009` 当作该分支执行证明。
- 迁移 RDP 时按现有 Windows hosted 前提运行 `TC-RDPS-NAT-08-mstsc-interop`（真实客户端图案、音频、截图与退出）和 `TC-RDPC-REF-01-termservice`（引用桌面、点击、断开；计划加 `--native-release`，调度用 `native_release=true`）。迁移 CI 服务或安装 UIA 时复用 `test_ci_services`、`test_ci_windows_posix_ssh`、`test_installed_desktop_upgrade` 对应契约与原 hosted 服务/安装升级流程，保留失败诊断、只重试查询不重复安装、清理和凭据脱敏。
- Linux Ubuntu 24.04 x64/WebKitGTK：hosted 运行 `test_background_job` 的 POSIX 合同及 V-04 的粘贴、文件和目录选择器。macOS 15 ARM64/WKWebView：同样验证 POSIX 生命周期及两个 chooser；粘贴用 `TC-155` 的真实剪贴板路径检查，`TC-BV2-OFFLINE-PASTE-001` 未声明 macOS native，不跨平台冒认。本轮只测 Windows。browser 不能证明 Windows 控制台或 OS 前台行为。

**证据和回退。** 按基线/候选分开保留脱敏事件、测试日志、workflow run/attempt、源码及 runner 身份、构建、case 摘要、`selection.json`、`ci-summary.json`、分片 `summary.json` 与 `runner_receipt.json`，在 `qa-ui-auto-report/` 下独立存放。逐项记录通过、失败、跳过、未跑及能力缺口。缺少真实前台观测时只能说调用参数已修正。若出现兼容问题，按具体创建边界撤回该组变更，保留失败材料；不回退到可见重试、跳过断言或放弃 WMI 分离。没有数据迁移或待用户决定的接口变化。

<a id="win11-results"></a>

## 6. Windows 11 本机实施与验证记录

2027-01-01，Windows 11 Pro 26300。按本轮要求只在本机验证。改动限于 QA 工具、回归测试及其入口，产品代码和用例断言保持原样。

- `Q/console_process.py` 为非交互命令设置 `CREATE_NO_WINDOW`。构建命令在真实终端中沿用原有控制台，重定向时显式传递标准输出和错误流。非 Windows 平台沿用原启动参数。
- `background_job.py` 分别处理启动 PowerShell 和 WMI 创建的 CMD，后者显式设置 `Win32_ProcessStartup.ShowWindow=0`。保留原有任务分离、日志、退出码、重启和按 PID 停止进程树的行为。
- 覆盖轮询、剪贴板、选择器、驱动、服务、安装、诊断和独立 CEF 验证脚本。被测应用、文件和目录对话框、交互终端和 MSTSC 保持原有显示行为。

### 控制台和前台

本机用独立日志目录、进程 PID、WMI 返回的 wrapper PID、会话和已有窗口句柄区分并发旧任务。原生用例期间有共享 Windows Terminal 宿主的新窗口，结合窗口事件和任务启动时间核对，归属不明的窗口不计入独立诊断。未停止旧任务。轮询使用离线命令响应，未连接 GitHub。

带控制台与脱离控制台两种父进程各运行一次独立诊断。两次均观测到参照窗口的显示和激活事件。进入辅助命令阶段后，均无新增可见控制台或前台切换事件，任务退出和两路日志正常。远程桌面上 `GetForegroundWindow()` 持续返回空句柄，**严格前台检查未通过**。保留原始失败，不能据此确认全程持有系统前台。

在独占、可交互的 Windows 桌面，从仓库根目录用 PowerShell 复验。探针会激活两个参照窗口，本机模式只查询剪贴板格式。严格检查遇到其他进程的前台切换也会失败，需结合报告中的窗口和进程记录判断。

```powershell
$env:PYTHONPATH = (Resolve-Path ".agents/skills/qa-ui-auto/scripts").Path
$env:QA_WINDOWS_CONSOLE_LOCAL = "1"
python -B -m unittest -v test_windows_console_visibility
```

### 本机回归

Python 工具及独立脚本测试共 332 项通过，5 项 POSIX 专用检查跳过。另行运行的严格前台检查见上。脱离控制台后，VNC 和 SocksCap 进程查询、RDP 和服务脚本的 PowerShell 输出检查均通过。目录审计、`pnpm check:refactor` 和 QA release 构建校验通过。原生用例使用独立的 `com.taomni.app.qa`、专用端口和单 worker。9 项预演均通过，实际执行按下表统计。

| 结果 | 用例 | 本机证据或限制 |
|---|---|---|
| 通过 | `TC-BV2-OFFLINE-PICK-002`、`TC-WS-022` | 3 次真实文件选择、2 次真实目录选择，含取消和恢复路径。 |
| 通过 | `TC-EXPLORER-016` | Windows Search 未返回可用的公开索引项，本次覆盖回退路径。 |
| 通过 | `TC-155` | 使用本机一次性回环 SSH 服务，134 步通过，含本地和 SSH 终端的 16 条系统剪贴板记录。 |
| 失败 | `TC-BV2-OFFLINE-PASTE-001` | 第 12 步系统前台句柄为 0，输入保护阻止发送 Ctrl+V。 |
| 失败 | `TC-RDPS-NAT-08-mstsc-interop` | 第 16 步 GDI BitBlt 返回无效句柄，未进入真实 MSTSC 阶段。 |
| 未跑 | `TC-MODULES-055`、`TC-MODULES-085` | 本机签名包来自其他源码版本，未绕过来源校验。 |
| 未跑 | `TC-RDPC-REF-01-termservice` | 缺少隔离的管理员环境及两个一次性账户，未改动本机账户和系统配置。 |

本地报告在 `qa-ui-auto-report/_local/win11-console-35772/`。独立诊断在 `observe1/`，实际用例见 `desktop1/`、`desktop2/`、`ssh4/` 和 `rdp1/` 下的 `summary.json` 与 `runner_receipt.json`。严格前台探针单独保存到 `qa-ui-auto-report/_local/console-*/`。运行产物不纳入版本控制。
