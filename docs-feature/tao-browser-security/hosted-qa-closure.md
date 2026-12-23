# 浏览器模块：三平台托管验收

本轮起点为 `feature/browser-security-p1` 的 `fa20bd43ee007ae0854bf7b9a9bfdfa0841bc3ce`。下列每次观察都绑定各自 SHA 和 attempt，不沿用旧提交的绿色结果。未取得原始 runner receipt 的条目不算执行成功。

## 第一轮：完整既定范围

[QA UI Auto Platforms 51205577067，attempt 1](https://github.com/engcapa/taomni/actions/runs/51205577067/attempts/1)，`workflow_dispatch`。按 1,357 份已注册用例、F-BROWSER-1 控件声明、15 个 V 的映射以及 CI 依赖图选出 84 个唯一 ID。包含全部 68 个已登记的 TC-BROWSER、Mobile 远控、签名 Mail、身份与控件契约、以及实际打开本地网页的文件入口。不按 runner 的 browser 模式泛选其他功能。TC-BROWSER-062 的前置 TC-BROWSER-021 已在集合内。使用显式 SHA、exact cases、三平台、两模式、自动分片和隔离的 native release QA 运行时；不发布问题或产品版本。

| 主机 | browser 计划 / YAML 不适用 | native 计划 / YAML 不适用 |
|---|---:|---:|
| Linux | 50 / 34 | 60 / 24 |
| Windows | 50 / 34 | 61 / 23 |
| macOS | 50 / 34 | 52 / 32 |

GitHub 的实际 selection 产物与本地规划逐项一致：15 个分片，323 个适用条目、181 个按模式或平台声明不适用，零政策缺口；所有用例摘要、源码及 runner 指纹、构建与平台身份一致。**此处只是计划。**

### 已取得的原始证据（2026-12-23 00:25 UTC）

- Linux/browser 的原始 summary 与 runner receipt 符合该 SHA：50 项实际执行，45 通过、5 失败。TC-BROWSER-037/038/039 的保存位置引用了未声明的夹具；TC-BROWSER-042 在 Markdown 文档显示后直接等待浏览器，没有点击所描述的普通链接；TC-UIC-DLG-browser-retire-identity 的破坏性确认框打开后未取到默认取消按钮焦点。失败保留，不以其他主机或后续版本替代。
- [Linux 原生构建](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160262503)被仓库自己的 Rust 格式门禁阻断：57 个非 vendor workspace 包中有 19 个文件不符合格式。相同命令在原 SHA 本地报告完全相同的文件。修复只使用标准 rustfmt，并将格式化后超过 800 行的三个浏览器测试模块按职责拆分；34 个原测试函数体逐个保持相同。`vendor/` 和格式阈值不改。
- [Linux 移动依赖契约](https://github.com/engcapa/taomni/actions/runs/51205577067/job/158160263181)停在 Vitest，并非 Rust 用例执行结果：飞书适配器的自定义代理面板把父表单草稿交给异步持久化队列，快速切换模式后丢失主机编辑。本地复现原断言 6 过 / 1 败。由父表单同步持有编辑，仍只在显式保存时提交；增加快速切换和不同字段同时编辑的回归。TC-MOBILE-004 的原有 43 个步骤保留，新增真入口切换、保存、重开和适配器不联网的断言。该单独的受影响保护用例不计入上述首轮 84 个。
- 其他分片、修复后的原生运行及最终固定 SHA 均需各自回执；不将截图、静态检查或一次通过标记为任一 AC 的整体通过。D6 的原生能力限制仍见[实现状态](implementation-status.md)。
