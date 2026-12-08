# TaOffice Craft 崩溃与文档打开耗时修复设计

基线为 `f45e3a3a0`。现场 Linux Mint 22.3 x86_64 使用 WebKitGTK 2.52.6，打开同一 XLSX 时两次进入整窗恢复。Word 和 PPTX 还出现首份文件就绪后继续打开文件耗时明显的问题。本轮复测使用同机的独立 Xvfb 桌面、QA debug 二进制和本地测试签名包。每轮仅启用被测模块，同一文档的操作使用副本。

## 根因和证据

- **Excel 崩溃。** 两份 WebProcess coredump 均记录 `SIGILL`，栈包含 `pas_panic_on_out_of_memory_error`、`WTF::BitVector::resizeOutOfLine` 与 `JSC::B3::prepareForGeneration`。安装包内实际是 57.1 MB 的 GridCraft Wasm。关闭 Wasm 的 OMG 优化层后，旧 Excel 包在隔离环境可连续打开现场文件，首次就绪从一次默认配置测得的 46.3 秒降到 20.5 秒。整窗恢复和 `1fd9e80f7` 的超时反馈属于崩溃后的处理。
- **四个编辑器的冷启动。** 模块发现建立签名信任时会校验压缩包与已安装文件树。此前首次请求前端资产会再建立一次相同的信任。Excel 诊断中，修复 JIT 后从双击到沙盒脚本开始仍花约 11.3 秒，Wasm 实例化只花约 0.5 秒。旧 Word 和 PPTX 从双击到沙盒脚本分别耗时 15.1 秒和 27.5 秒。[模块发现](../src-tauri/src/plugin/discovery.rs) · [前端资产](../src-tauri/src/plugin/frontend.rs)
- **Word、Excel、PPTX 的下一份文件。** 每个独立标签都建立新的 `CraftViewer` 和 iframe，连接后再次请求整个签名 Wasm，同时读取文档。宿主校验实际 Wasm 字节后交给沙盒实例化。旧版第二次打开时，Word 从沙盒连接附近到 Wasm 实例化开始约 7.8 秒，PPTX 约 12.7 秒，实例化本身分别约 1.3 秒和 2.3 秒。在这些样本上，运行时资源的重复读取、校验和传输是主要耗时。单独关闭 OMG 的 Word、PPTX 对照没有观察到与 Excel 同样的改善。[文档加载](../src-tauri/crates/taomni-plugin-api/frontend/craft/CraftViewer.jsx) · [已安装资源校验](../src-tauri/src/plugin/verify/installed.rs)
- **PDF 的下一份文件。** PdfCraft 从工作区表面持有一个运行实例，通过文档 ID 收发打开、切换和保存请求。同一工作区内保留首份 PDF 时可以直接使用已就绪沙盒。首开和关闭全部后再开启需要启动整个运行时。不同窗口各自拥有运行时。已有结构适合进一步检查第二份 PDF 的字体、解析及首屏绘制耗时。[PDF 工作区](../src-tauri/plugins/taoffice-pdf/renderer/pdfWorkspace.js)

采样点采用双击、沙盒脚本开始、Wasm 实例化开始与完成、编辑器就绪、文档实际就绪。诊断包仅增加时间戳，使用原版 Wasm。单次对照用于定位瓶颈，测量环境仍有其他构建任务，数值用于描述本轮实际观察。

## 本地原生复测

每轮只启用当前编辑器。表中第二份指保留第一份标签时打开另一份文件。Excel 现场样本另做了关闭重开，首次 5.14 秒，重开 5.25 秒。两份 coredump 来自现场旧版本，候选复测的恢复日志只记录窗口注册。

| 编辑器 | Wasm 大小（旧版 → 本轮，MB） | 旧版首份 / 第二份（秒） | 本轮首份 / 第二份（秒） |
| --- | ---: | ---: | ---: |
| GridCraft（Excel） | 57.1 → 30.9 | 46.30 / — | 5.48 / 2.96 |
| WordCraft（DOCX） | 98.9 → 58.3 | 18.90 / 8.48 | 6.58 / 2.98 |
| DeckCraft（PPTX） | 150.1 → 55.8 | 28.80 / 13.66 | 7.04 / 3.74 |
| PdfCraft（PDF） | 166.7 → 85.4 | 47.22 / 2.16 | 10.62 / 2.26 |

最终包两次打开后各记录一次 Wasm 请求，原件摘要一致。已发现的 Excel 模块在实际 Wasm 字节变更后拒绝下发，恢复签名原字节并重试后正常就绪。纯基座完成 WebAssembly 函数调用和真实 PTY 输出检查。 [最终原生结果](../qa-ui-auto-report/_local/manual/excel-jsc/evidence/native-last.log) · [旧版双文档结果](../qa-ui-auto-report/_local/manual/excel-jsc/evidence/native-two-documents.log)

## 方案与决策

**DEC-01 已实施。** Linux 桌面基座默认关闭 JSC 的 Wasm OMG 优化层，保留 Wasm 基线执行层和 JavaScript JIT。四个 Craft 构建指定 Rust `opt-level=s`，由 wasm-bindgen 移除发布产物中的调试名。核心注册表复用发现、启用或刷新时已验证的版本快照，每次实际服务资源仍校验字节哈希，发布响应前重新核对激活状态和快照。版本为 Excel 0.4.64、Word 0.6.51、PPT 0.3.60、PDF 0.3.43。四平台签名输入继续经生产 Vite 配置构建，数据模式和备份声明继续使用各模块现行契约。 [Linux 启动](../src-tauri/src/main.rs) · [构建脚本](../scripts/taoffice-craft/compile.py) · [前端接入契约](../docs-feature/taomni-modular-frontend-contract.md)

**DEC-02 已实施。** Word、Excel、PPTX 在同一窗口、同一模块版本和同一激活代次内共享已验证的不可变 Wasm。各文档拥有自己的 iframe 实例、输入端口、文件授权、字体计划和编辑状态。通过 `ModuleDocumentPane` 向 Craft 文档源提供可选的激活标识，`CraftViewer` 连接时从共享加载器取得引用。首次请求沿既有签名资源协议取得 Wasm Blob，并发打开等待同一个请求。每个沙盒从 Blob 生成自身实例。[文档宿主](../src/components/viewer/ModuleDocumentPane.tsx) · [共享加载器](../src-tauri/crates/taomni-plugin-api/frontend/craft/craftRuntime.js)

共享加载器按窗口持有引用，关闭最后一个文档后释放。模块失效或换版本时，新请求使用新的激活代次。失败请求清除缓存，重试重新走签名资源读取。关闭一个等待中的标签只撤销该标签的回调，最后一个等待者关闭时终止请求。另一窗口或旧核心缺少共享标识时通过现有资源路径独立启动。PDF 工作区继续由已有的共享实例管理。若 PDF 第二份文件仍慢，用文档字节、字体和首屏三个时间点确定该格式的优化落点。

## 实现和验收

| 验收 | 可观察结果 | 实现与验证 |
| --- | --- | --- |
| AC-01 Excel 崩溃 | 现场 XLSX 副本与公开样本都显示真实工作表，关闭重开后编辑器和主窗继续可用，原件摘要一致 | TASK-01 Linux 启动配置和 Craft 构建已实施。V-01 使用 TC-TAOFFICE-203 和现场文件副本，保存恢复日志、资源轨迹和工作表截图 |
| AC-02 冷打开延迟 | 四个编辑器从文件选择到实际内容就绪，记录签名读取、Wasm 体积和总耗时。当前模块重新激活后依据最新授权服务资源 | TASK-02 核心信任快照复用已实施。V-02 对照四个签名模块和相同样本，另跑 TC-MODULES-018 以及注册表篡改、禁用和读取中撤销测试 |
| AC-03 同窗口接续打开 | 保留第一份文件再打开不同文件，Word、Excel、PPTX 在该窗口持有文档期间各自只读取一次已签名 Wasm。两个标签的内容和待保存编辑各归对应文件 | TASK-03 共享 Craft 资源加载器已实施。V-03 扩充 TC-TAOFFICE-180 检查资源请求数，保留 TC-TAOFFICE-175/176/177 的切换与保存归属检查 |
| AC-04 PDF 多文档 | 保留第一份 PDF 时，第二份通过同一运行时实际解析和绘制，切回显示第一份内容 | TASK-04 复用 PDF 工作区并对准备、打开和切换分段。V-04 以 TC-TAOFFICE-178 为入口记录运行时请求数和两份页面内容 |
| AC-05 失败与生命周期 | 损坏资源被拒绝，恢复签名原字节后可以重试，禁用和换版本时晚到的结果无法进入新文档 | TASK-02、TASK-03。V-05 使用 TC-MODULES-018、TC-TAOFFICE-201/202 及候选共享加载器的关闭、并发、拒绝与重试检查 |

TASK-01 至 TASK-03 由当前补丁交付。性能验收固定同一组样本、WebView 和 QA release 构建，分别记录首开、第二份文件和关闭重开的原始样本及 p50/p95。检查范围包括 Linux WebKitGTK、Windows WebView2 和 macOS WKWebView。三端 GitHub 选集包含受影响入口、纯核心 WebAssembly 和完整 `crash-regression`。本机测试签名记录与正式 GitHub 回执分别保留。
