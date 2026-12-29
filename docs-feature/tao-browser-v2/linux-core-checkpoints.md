# Linux Core 与本地验证记录

[任务看板](implementation.md#task-board) · [历史 Windows 回执](windows-core-checkpoints.md) · [CEF 单独评审](g-cef-01-review.md)

## 2026-12-29 · 接手基线

- 分支 `feat/browser-v2`，本地与远端起点均为 `f3d78fa0eaafd65d86139e2d552df8481edd1cdc`。当前完整 Git 对象库、远端公布的引用和仓库提交 API 均未找到 `6449fdd52`、`65b1863b1`，API 两次返回 422。没有拿到 diff，无法判断内容或等价提交，未合入。
- 本机 Debian 13 x86-64，Linux 6.18.64，glibc 2.41，Node 22.22.0，pnpm 10.32.1，Rust 1.94.0，Python 3.12.14。用户指定只在 Linux 实测，其他系统的历史回执不计为本轮证据。没有触发 GitHub 工作流、合入主分支或发布。
- 本轮 Browser 用独立 Chromium 140.0.7339.16、单 worker、每用例独立上下文。Native 目标为 `com.taomni.app.qa`、WebKitGTK 4.1 和独立 Xvfb。下文路径相对忽略目录 `qa-ui-auto-report/`，保留本地 `summary.json`、`runner_receipt.json` 和各用例目录。静态检查、失败和运行中变更的回执均不参与通过统计。托管结果全部待补。
- 初始产品输入 SHA-256 `47e463c2e749236adc08816b8f4613c73687f751b7b1702300a9d37eaa3fea93`。先前 20 个 vendor 文件的 rustfmt 差异仍在，未重写第三方代码。

## 01G · Linux 独立 Core 观测

保留 TC-BV2-009 的 85 步、全部四项 requirement、48 个旧命令及两个过渡命令的真实调用、相邻入口和零外发检查。新增 Linux Native 目标。已有 policy 选择和空依赖不变。预检绑定当前源码、隔离回执、QA 标识、二进制摘要和 XDG 专属目录。先在文件内查找现役及退役标记，再用 `readelf` 独立读取依赖表。检查应用资源位置、运行映射、进程树和两个 WebKit 子进程，按 PID、启动时刻和当前映像复核 driver 所属进程。每次观察必须认出真实主窗口，合成旧文件保持不变。

观察边界为该 QA 可执行文件和上述时刻，不能证明发行安装器、任意第三方动态载入或采样间隙的全部行为。单测已覆盖来源不符、错 XDG 根、错平台、退役处理器、丢失 WebKit 对照、出现 CEF 及进程被替换。脚本测试 77/77，`pnpm check:refactor` 通过。24 个声明支持 Linux 的 TC-BV2 Native 案例通过 dry-run，均未据此计为实测。

### 首轮环境诊断

| 运行目录 | 结果与原因 |
|---|---|
| `linux-core-b1/run-20261229-155902-015896324` | 0 通过，8 失败。Vite dev 首屏、导航和控件超时 7 项。009 遇到运行期间修改观察器造成的导入错误。回执不稳定。 |
| `linux-core-b2/run-20261229-160749-103219858` | 009 的 85 步执行通过。运行期间观察器变更，`identity_stable=false`、退出码 1，此次不计通过。 |
| `linux-core-b3/run-20261229-160944-429544915` | 脚本测试文件在本次启动后更新，主动中止。没有完成回执。 |

冷启动单用例捕获 2,328～4,058 次模块请求。此后使用相同入口、相同预览替身和 Vite `mode=qa` 的本地独立构建，额外保留观察器动态导入的八个原始 TypeScript 入口，引用同一份构建内的共享模块。preview 只绑定 `127.0.0.1:5001`。未改动产品源码、用例内容或等待门槛。用例清单指向仓库原 YAML，显式过滤 ID，要求全部通过。

### 字体与控件可见性

`linux-core-b4/run-20261229-161155-765388152` 同源，3 通过、5 失败，0 跳过。009、027、OFFLINE-MAIL-002 执行通过。APP-PROXY-001 第 19 步的状态节点已经带有正确保存端口，Playwright 连续 47 次判定为隐藏。DRAFT-001 第 25 步编辑结果不符，OFFLINE-MAIL-003 第 50 步、SESSION-001 第 14 步和 SETTINGS-STATE-001 第 18 步未能完成可见交互。该轮截图大面积缺失文字，作为诊断记录保留。

隔离对照发现本机 Fontconfig 默认把 Inter 和 sans-serif 映射到 OpenAI Sans WOFF2。该 Chromium 的三行测试文字高度均为 0。仅对 QA 子进程设置本地 `FONTCONFIG_FILE`，继承系统规则并排除 `/usr/share/fonts/openai-sans/*.woff2` 后，Inter 匹配 Noto Sans，三行高度变为 15、24、15 px，中英文均可见。未改动系统字体或应用设置。

### 01G 首批可复核 Browser 回执

`linux-core-b5a/run-20261229-162043-828341115` 在上述字体配置下执行 TC-BV2-009、TC-BV2-APP-PROXY-001、TC-BV2-DRAFT-001，3 通过、0 失败、0 跳过。用例与运行回执均为退出码 0。核对原 YAML 摘要和 24 个回执文件的大小、SHA-256。产品输入同接手基线，runner SHA-256 `f04d084339b6ad6054d8dc6b881523ccf6398d0eb788e954930163748d495e66`，执行期间稳定。009 的五份分阶段观测与菜单、模块管理截图保留在用例目录。尚待 Linux 原生进程证据、相邻工作流和托管验收。
