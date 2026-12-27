# SocksCap macOS 运行中断与恢复要求（2026-12-27）

分支：`fix/sockscap-macos-runtime-stability`。目标是在不取消现有签名、授权、主机所有权和残留捕获保护的前提下修复能够从源码证实的缺陷，并保留真实的首次故障及清理证据。没有改变 Redirector 的固定上游版本（0.12.11）；Linux 和 Windows 捕获策略不随此修复更换。

## 现场证据

以下为故障诊断、macOS 系统日志及只读进程/扩展状态交叉核对的时间线（本地 UTC+8）。PID 是当时采集值，不应在其它会话直接作为操作对象。

| 时间 | 观察 |
| --- | --- |
| 12-26 19:56:36 | 历史故障会话开始。 |
| 12-26 20:07:08.695 / .762 | 会话断开（约 10 分 32 秒后）；记录了 26 次 Swift UDP continuation 警告，其中 24 次在集中断开前。 |
| 12-27 11:37:04 | 当前故障会话开始；Core PID 1437，bridge PID 6746，Provider PID 6748。 |
| 12-27 11:58:14 | 诊断记录的最后一个 flow。 |
| 12-27 11:58:42 | 诊断记录的最后一次 bridge heartbeat。 |
| 12-27 11:58:43.646 | 系统日志 C1 control IPC 断开（IPC detached，Plugin initiated）。不是首次安装授权失败。 |
| 12-27 12:52:59 后 | 另一次进程采样中，module host 9620 / watchdog 9621 随后消失。 |
| 12-27 12:55:24–45 | module host 12715 / watchdog 12716 可见。 |
| 12-27 12:55:47 | 两个宿主进程均消失；Provider 6748 仍存活。 |
| 12-27 12:55:51 | module host 12784 / watchdog 12785 替换出现。 |

- 用户复制的诊断状态为 `recoveryRequired`，信息为 `Redirector bridge event channel closed; run Recover`。bridgeHealthy=false，bridge 6746 已消失；Provider 6748 仍存活，launchd 显示 runs=1、last exit never，系统扩展显示 activated/enabled。Provider 进程活着并不等同于逻辑捕获仍工作。
- `recoveryJournal.clean=false, phase=active` 是上次记录未被确认清理，不是当前捕获仍在 active 的证明。原有 Recovery 阻断是为防止在未知残留捕获上重复开始。
- 本次会话累计 flowsTotal=922 (proxy=99/direct=788/block=35)，flowFailures=60，flowCapacity=512、FD limit=4096 是限制值，不是当时实际并发数或耗尽证据。没有据此认定 FD 耗尽。
- 本次系统日志中 41 次 Swift `readDatagrams() leaked its continuation!`，40 次早于最后 heartbeat；历史日志亦出现此警告，包括本机回环连接异常。可疑关联不等于触发已被证明。
- Core 的标准输出/错误输出指向 /dev/null；module host stderr 被丢弃，bridge 继承这一输出环境。没有 11:58 故障瞬间对应的旧 module host 进程退出状态或原始 bridge 错误。12:55 后宿主替换与同类失效机制吻合，但不能倒推 11:58 的具体首因。

## 已证实的源码缺陷与修复边界

1. **共同宿主的存活判定**（`src-tauri/src/plugin/host.rs` 及 `plugin/host/`）。旧逻辑基于最后收到 heartbeat 时间；Registry lifecycle 锁、发现/签名校验和 Core 自身被暂停/未调度，都可能导致监督者根本没有机会发出或读取探测。超时后旧宿主被终止，独立 bridge 监视绑定的 module host PID/birth，因而能在 Core 仍存活、Provider 仍存活的情况下停止捕获。此误判条件从源码可证，实际记录中也观察到宿主换代；尚未取得故障瞬间的锁/探测记录以确认这就是 11:58 首因。候选修复在实际发送 heartbeat 后才开启失败窗口，监测自身出现完整超时窗口的调度间隔时进行新探测，而不是虚构 ACK 或延长正常请求截止时间。真实退出、持续不应答、权限/生命周期失效必须继续触发有界恢复；不放松签名、进程 birth、写锁、请求取消或 cleanup 确认。
2. **macOS 管理通道取消与诊断**（`taomni-redirector` 共享协议、SocksCap module bridge 和 Core runtime）。旧的跨 select/timeout 的读行是取消不安全的；分段读取在取消时可能丢弃已消费的部分 JSON。改为保留有限长度的帧缓冲，维持协议版本、session、generation 和 request id 的约束。真实终止消息/退出状态和首个错误须先记录；旧 `capture_loop.rs` 中 `disable_result?` 可能用清理阶段 EOF 覆盖首个错误，用户看到的无前缀 event channel closed 与此路径吻合。清理失败必须作为独立信息保留；相同会话的有效 inert-stop 及子进程退出是清理证据；但 0.12.11 的 Provider 没有确认配置已应用的 ACK，成功写入 inert 配置也不能宣称残留风险已解除，故意外中断仍保守地要求 Recover。旧格式会话/协议兼容；不因错误猜测成功，不擅自重启捕获。
3. **可追踪、有限且写入失败不阻断恢复的发布诊断**。产品不依赖此前被丢弃的 stderr。Core 记录结构化、脱敏的宿主退出类别/PID/时间及 bridge 事件、session、首错类别、清理结果和状态，日志路径为 profile data 下的 `cache/diagnostics/plugin-host-runtime.jsonl` 及 `cache/diagnostics/sockscap-redirector-runtime.jsonl`（各上限 1 MiB，保留一代 `.jsonl.1`）；诊断写失败不能驱动终止或阻碍恢复。现有 SocksCap diagnostics 增加可选 `moduleHostFailure`（macOS）及 bridge 字段；旧消费者及非 macOS 返回仍兼容。
4. **上游假设仍未闭环**。Provider UDP continuation 警告可能关联上游 UDP 取消时未正确恢复 continuation、内存/资源泄漏或连接时序；项目没有该已签名上游 Provider 实现源码，本次不修改、不替换签名 0.12.11 的 Redirector。不能把修复 Taomni 的管理层缺陷当成证明已消除上游警告或全部间歇性中断。需要下一次 active 会话的首错、PID/退出状态、Provider 系统日志和长稳数据判定。

## 回归覆盖与执行门槛

本地运行只限单元、静态契约、格式及构建检查；原生真实 IPC/进程/签名/权限/系统扩展通过 GitHub 工作流验证。以下是候选变更需要的覆盖，不是完成的运行成绩。

| 风险 | 覆盖及必须核查的结果 |
| --- | --- |
| 共同宿主存活误判，真正失效不再被发现 | Rust HostSupervisor 测试：监测间隔超时不能单独判 peer failure；有连续观测的未响应 probe 仍须超时；旧请求超时、对端时钟不影响本地单调时钟、重启预算与真实退出保持。托管 `qa-modular-upgrade.yml` 的 `host_only=true, head=<candidate SHA>` 三端真实 HostProcess / owner / cancellation / Vault / snapshot / restart gates，核对全部退出、writer lease、能力撤销与重新激活结果。 |
| 协议截断/取消、首错丢失、错误地解除 Recovery | `taomni-redirector` 帧读取单元测试；macOS Core/bridge 终止及诊断单测（包含旧协议合法终止、错会话/代际、未经确认的 cleanup、EOF/坏帧、首错保留）；有限诊断日志轮转、脱敏及错误非阻断测试。 |
| 已签名模块在待机之后可用 | TC-MODULES-073 (macOS/Windows) 原有签名/package hash、真实 Test Target、adopted rules、writer lease、disable/re-enable、文件变更、legacy digest 断言全部保留；增加 12 秒（超过默认 10 秒心跳超时）空闲后再次真实 policy decision 与 writer lease。证明使用体验的 idle re-entry，不证明同 PID 或活跃 Provider 未中断；不伪造 Registry lock 注入。 |
| macOS 首次激活取消、清理与签名资源 | TC-MODULES-080 保持原始 pending 宿主/bridge/launcher 身份回执并验证 disable 后全部退出、socket/journal/lease 清理；TC-MODULES-082 核对安装器签名及资源。没有增加第二个 pending 断言：该 verb 会覆盖原始回执，不能将覆盖后的身份检查冒充原进程连续性证明。 |
| Windows 透明捕获 | TC-MODULES-085 真实签名 WinDivert 损坏拒绝、helper / 转发端口 / 正常停用与卸载清理，TC-MODULES-073 用户策略验证，保留 `sockscap_win11_scenarios` 等 Rust capture contracts。 |
| Linux 有/无权限 | 保留 Linux nftables + cgroup v2 / launch-only 现有 Rust 单元/集成契约（`sockscap::capture::linux`、`sockscap_capture_contracts`）；launch-only 路径不存在 macOS/Windows 的 Test Target 控件，不能用模拟按钮冒充真实测试。现有 Python `test_sockscap_linux_{direct,e2e,multiprofile_e2e,soak}.py` 提供旧的真实捕获场景，仍需要获授权托管 Linux 执行及对应证据；没有用 YAML 宣称这些旧测试已经运行。 |
| 通用模块 lifecycle / 核心兼容 | TC-MODULES-007/012 验证真实已签名宿主启用、停用、数据保护及运行中 snapshot；TC-MODULES-108 签名更新/握手失败回退；TC-MODULES-094 三端 core-only 无模块时仍报告残留恢复，原旧 journal 字节保留；TC-MODULES-074/093 browser 状态及缺失模块提示；不修改 SDK `coreApiVersion: "1"` 或生产签名身份。 |

既有 case ID、covers、fixtures、modes 和签名能力限制不变，因此无需新增 policy/dependencies 边或测试 ID；更新 feature-list 的文件映射与 idle-reentry 契约。PR 计划默认排除签名能力，必须使用可信 GitHub dispatch 补齐签名 case。用同一候选 SHA：
- `QA UI Auto Platforms`，`scope=selected`，明确指定 signed TC-MODULES-007/012/073/080/082/085/108，`modes=browser,native, native_release=true`；如 `exact_cases=true`，保持 features/tags 为空。
- 另行运行 TC-MODULES-074/093/094 等 core-only / browser / native 兼容回归及该变更涉及的 crash-regression、ui-contract 常规选择。使用实际平台/模式和能力过滤，核对选择结果、各 shard summary、runner receipt 的 source SHA、case digest 和 binary identity。
- 三端真实宿主 gate 及上述签名用例的缺失、过期、跳过或失败不能用本地单元测试结果替代，也不能据此宣布 Linux/Windows 真实捕获无 regressions。

### 仍需已批准 active macOS Provider 长稳与故障场景

TC-MODULES-080 的 hosted fixture 仍仅允许首次批准 pending 与 disable；现有批准 active、持续实际流量和有控制的故障注入没有对应受支持的 fixture / runner 能力。保持此限制，不用 browser mock 或只读状态替代实际扩展证据。建立授权的 macOS 签名 QA 环境后，要求：

- 从已经完成授权的启动入口，分别验证应用范围/全局范围，持续 TCP + UDP/DNS 请求、浏览器 QUIC block，跨越历史 10–22 分钟故障窗口（至少 2 小时、建议 24 小时）；记录服务健康、session/bridge/host/Provider 身份、实际 routes/flow errors、连接结果、系统扩展和内存/FD/任务数趋势。
- 挂起 Core 观测或模拟真实 heartbeat 无应答，以及可控 bridge/host/Provider 停止等隔离故障；看实际是否真正应对、首个错误是否保存、相同会话 inert cleanup 是否可验证、残留未知时 RecoveryRequired 是否阻止重复 Start；再次通过真实 Recover→Start 恢复代理且没有旧进程/旧捕获/私有 socket 或 lease 残留。
- 复现/上报 Swift continuation 告警，使用同一实验的系统日志与 Taomni 新诊断交叉相关。若确认触发出自上游 Provider，须验证受信的上游修订及签名资源、协议兼容、权限回归后再单独更新版本。

只有获得实际长稳和匹配候选 SHA 的跨平台执行证据才可关闭本问题。不声称现有观察已经证明所有故障都来自同一个首因。

用户本次确认仅保留本地修复分支，不推送 origin。因此三端托管执行与签名 Provider 长稳测试均记作待验收（不是已通过），也不创建 PR、合并或发布。

## 本次静态 QA 检查

以下目录/选择验证在候选提交前的工作树执行，不是 QA 执行回执。采用仓库已有 venv（Python 3.12.16），未安装依赖或改变环境配置。

- `PYTHONPATH=.agents/skills/qa-ui-auto/scripts python3 -m qa_ui_auto.audit --gate`：退出 0，控制覆盖 gate 相对既有 baseline 无倒退。Required 2313→3677、covered required 2030→2877、shallow 62→61、orphans 10→10（全仓库 baseline 对比，不把增长归功于本修复）。代码提交后用既有 Python 3.12 venv 复跑，结果相同。未请求 release-evidence gate。
- `PYTHONPATH=.agents/skills/qa-ui-auto/scripts qa-ui-auto-report/_local/venv312/bin/python -m qa_ui_auto.ci plan --scope selected --event-name workflow_dispatch --exact-cases --case-ids TC-MODULES-007,TC-MODULES-012,TC-MODULES-073,TC-MODULES-080,TC-MODULES-082,TC-MODULES-085,TC-MODULES-108 --modes browser,native --native-release`：退出 0，计划无 capability gap；Linux 3、Windows 5、macOS 6 个 native case，28 个平台/模式不适用。签名 fixture 验证 candidate source SHA，不能用旧 binary 替代。
- 同样的计划命令用 `--case-ids TC-MODULES-074,TC-MODULES-093,TC-MODULES-094`：退出 0，无 capability gap；三端各选择 2 browser + 1 native，共 9 个 case/平台/模式组合，9 个不适用。
- 另用 `--case-ids TC-MODULES-094 --tags crash-regression --module-profile core-only --modes native --native-release`：退出 0，12 个 native shard、94 个 case/平台/模式组合、113 个不适用、0 gap；三端均明确选入 TC-MODULES-094，不依赖 signed-module 能力。core-only profile CLI 要求 crash-regression tag，不能省略。
- 对工作树的 tracked/untracked 路径使用 `qa_ui_auto.dev_contract.evaluate()`、当前 case/policy catalog：退出 0，无 errors/warnings。代码提交 `04dc1b26d` 后正式运行 `PYTHONPATH=.agents/skills/qa-ui-auto/scripts qa-ui-auto-report/_local/venv312/bin/python -m qa_ui_auto.dev_contract --base origin/main --head HEAD`：退出 0，27 个 product files、1 个 QA case file。
- 上述两个 plan 首次使用系统 Python 3.9，在 runner 模块的 PEP 604 类型联合语法处失败；改用现有 Python 3.12.16 venv 后成功。不修改 runner 以绕过错误。

### 候选本地单元与格式检查（联合修复分支）

从仓库根目录执行的等价命令和已取得的结果（本机 macOS）：

| 命令 | 结果 |
| --- | --- |
| `cargo test --manifest-path src-tauri/Cargo.toml -p taomni-host-gates --lib` | 32 passed |
| `cargo test --manifest-path src-tauri/Cargo.toml -p taomni-redirector --lib` | 10 passed |
| `cargo test --manifest-path src-tauri/Cargo.toml -p taomni-sockscap-api --lib` | 48 passed |
| `cargo test --offline -p taomni-sockscap-tools --lib --no-run`、`cargo test --offline -p taomni-sockscap-tools --lib -- --skip module_exit_after_apply --skip provider_disconnect --skip requested_stop_waits --skip pending_approval_launcher`（在 `src-tauri/` 下） | 工具测试编译成功；5 个纯单元 passed（包括 flow admission、身份、路径）；4 个真实子进程测试留给 hosted CI |
| `cargo test --offline -p taomni-host-gates --test lifecycle --no-run`、`cargo test --offline -p taomni-host-gates --test lifecycle -- --ignored --list` | 跨平台宿主进程 gate 编译成功，列出全部 8 个预期场景；同步更新 `.github/workflows/qa-modular-upgrade.yml` 中生命周期场景数 7→8；未在本机执行 |
| `cargo check --offline -p taomni-plugin-sockscap` | macOS 模块检查通过 |
| `pnpm exec vitest run src/lib/sockscapRestart.test.ts src/lib/sockscapPreflight.test.ts src-tauri/plugins/sockscap/renderer/UpstreamSourcePicker.test.tsx src-tauri/plugins/sockscap/renderer/SocksCapPanel.test.tsx` | 4 files / 76 passed |
| `cd src-tauri && cargo fmt -- --check` | 全仓库检查失败：未改动的 vendor/ironrdp-* 20 个文件有原有格式差异；非 vendor 已更改 Rust 文件检查无格式差异。没有为通过检查而格式化 vendor。 |
| `pnpm build` | TypeScript、IPC contract、模块边界检查通过；未跟踪且被 git 忽略的 Visio `wasm/.build/cache` 5 个生成文件触发源码行数门禁，因此组合任务未完成 |
| 不改动门禁或本机生成缓存，在一次性目录复制候选 tracked + 新增源码，执行原始 `scripts/source-file-size.mjs` | 6,954 个源码文件检查通过，8 个既有例外；29 个修改 Rust 文件单独 rustfmt 检查通过；`git diff --check` 通过 |
| `node scripts/ui-standard-lint.mjs`、`pnpm build:mobile`、`pnpm exec vite build`、`pnpm exec vite build --config src-tauri/plugins/sockscap/vite.config.ts` | 全部通过；桌面与移动前端及单独的 SocksCap 生产 ESM 包构建成功 |
| `node --test scripts/modular-boundaries.test.mjs scripts/release-modules-workflow.test.mjs`（使用既有 Python 3.12 venv） | 30 passed；另跑的 `scripts/release-workflow.test.mjs` 中 20 passed、2 在本机缺少 GNU `sha256sum` 时失败。首轮模块发布脚本因系统 Python 3.9 无 `tomllib` 失败，使用既有 venv 重跑通过；不改脚本或绕过散列校验。 |

默认 Core 检查先遇到本机默认 C++ SDK 缺少 `utility`；临时设置已有 SDK 的 `CPLUS_INCLUDE_PATH` 后继续，因本机没有 CI 所要求的 MIT Kerberos 而在不相关的 `libgssapi`（`gss_*_iov` 导入）失败。使用已有 `protoc` 29.3、临时 SDK 路径，并仅关闭与 SocksCap 无关的 HBase Kerberos feature（保留 `voice-capture`）进行 `cargo check --offline --lib --no-default-features --features voice-capture`：**通过**（macOS Core，包括新的 bridge stop/诊断接口）。不修改依赖、Cargo feature 定义或系统环境。默认 feature 组合仍须在 CI 验证。

使用相同的编译环境，在 `src-tauri/` 执行 `cargo test --offline --lib --no-default-features --features voice-capture sockscap::redirector::runtime::tests`（`CARGO_TARGET_DIR=target/qa-ui-auto`）：完整测试目标编译耗时约 15m37s，**8 passed / 0 failed**。随后在 Cargo 输出的同一已编译 test harness（`target/qa-ui-auto/debug/build/taomni/b17da6a05bd8faf2/out/taomni_lib-b17da6a05bd8faf2`）定向执行 `sockscap::redirector::diagnostic_log::tests`（**2 passed**）和 `sockscap::redirector::scope::tests`（**5 passed**）。在代码提交后重复调用 Cargo 会重新生成编译目标，故取消了重复构建并直接执行已成功生成的同一个测试 harness；不执行 harness 的其它、可能跨越系统/真实进程边界的测试。合计 15 个 Core 专项测试通过，没有安装、启动或停用真实 Provider。

Core 与 SocksCap 模块独立发版。完整修复需要同一候选来源的新 Core 和新签名模块；本次协议兼容支持滚动升级，但只更新一个组件不能覆盖全部修复。候选不生成/替换生产签名包、不更新上游 Redirector 版本。

以上 HostSupervisor 单元验证以外，新增真实进程 gate `src-tauri/crates/taomni-host-gates/tests/lifecycle.rs::delayed_core_monitor_does_not_restart_a_healthy_host`。已发探测并成功取得 RPC 后，监督者暂停调用超过 heartbeat timeout，再断言实际 hello process 的 HostTick::Healthy、Running、无新故障记录、正常 RPC 及明确 stop；不在本机执行该 ignored cross-process test，使用三端 GitHub host-only gate。Rust 单元结果与 Vitest 结果不等同于该真实进程测试或签名扩展长稳通过。
