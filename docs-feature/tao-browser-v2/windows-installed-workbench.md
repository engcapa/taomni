# Windows 已安装浏览器与工作台联合验证

## Windows 签名边界

Taomni 自研的 `taomni-plugin-tao-browser.exe` 和 `taomni_browser.dll` 保持未签名。构建时检查两个 PE 文件的证书表为空。CEF 和第三方运行库按固定版本、原始字节和文件清单核验，保留原有签名。安装时的 Windows 提示由系统策略决定。程序不代替用户确认，不向证书库写入任何证书。

完整的 `.taomni-plugin` 仍需独立的 `.minisig`。Core 校验签名、模块元数据、清单、归档摘要和已安装文件，并保留原包作为后续核验依据。正式目录、更新器和模块继续使用现有发布公钥。未绑定安装证明的独立程序仍走原来的 WinVerifyTrust 检查。验签失败没有备用启动路径。

本地候选只对启用了调试断言的 Windows x64 QA 桌面有效。构建固定一份包的 SHA-256、一次性签名公钥和本地站点端口。应用标识必须是 `com.taomni.app.qa`，激活版本必须是 `tao-browser/versions/0.1.0`。临时私钥仅用于两份 QA 包，正式验签器必须拒绝它们。升级包只用于验证安装、回退和数据保留，不能由本次固定的桌面直接启动。

## 运行链路

1. 安装器先激活基础包，再验证篡改的升级内容无法替换当前版本。恢复正确内容后升级到 `0.1.1-qa.1`，回退到 `0.1.0`，检查原有数据。仅保留安装器产生的激活指针、两个版本和签名证明供隔离桌面复用，不复制数据目录。
2. 在全新 QA 档案中启动桌面，从设置手动启用模块并打开工作台。SDK 宿主校验内置的清单摘要和全部 236 个运行文件。每次引擎启动只物化已核验的短路径副本，持有禁止写入和替换的句柄至退出确认。
3. CEF 158.0.7 使用 D3D11 和单独批准的标准 AppContainer 网络策略。核对实际网络服务 SID、低完整性、只读执行权限、数据隔离、GPU 和子进程角色。工作目录与用户数据分开。只给网络服务的两个空启动目录授予不继承的读执行权限。拒绝自动降级。
4. 每个页面持有数据目录租约。最后一个页面收到结束回执、引擎及 Job 回收后释放 `.cef-owner`。同一宿主里的第二个标签仍开着时不能释放。无法确认退出或标记被替换时继续阻止使用，禁止删除旧标记重试。
5. 此版本仅允许固定的 `http://document.taomni.test:<port>/`，在本机映射到回环。自定义 HTTP 代理只能连接固定的本机上游。未授权的目标、方法、CONNECT 或代理失败均不能转为直连。普通生产构建仍关闭引擎，不接管外部链接。

## 复核步骤

使用仓库 Windows x64 工具链、已核验的 CEF 158 minimal SDK、bootstrap 和运行文件。以下工具位于 `qa-ui-auto-tests/native/browser-v2/windows/`。只在独立 QA 环境执行，各次桌面和引擎测试串行运行。

1. 生产配置构建插件前端。CMake 为插件的 `native` 目录启用 `TAO_WINDOWS_CANDIDATE`、`USE_SANDBOX` 和 Release，将构建目录设为 `qa-ui-auto-report/_local/bv2-product-win158`。执行 `product_stage.py`，保留其输出的 `indexSha256`。
2. 以该摘要为编译变量 `TAOMNI_CEF_RUNTIME_SHA256`，在 `qa-ui-auto-report/_local` 下的独立 Cargo 目标目录构建 `taomni-plugin-tao-browser` 的 `windows-cef-candidate` release。用 `product_package.py --host <exe>` 产生新目录，再用 `product_package.py --verify <目录>` 运行 Core 安装器及回退。每次使用新目录，不能混用不同签名和摘要。
3. 将回执的 `workbench.sha256`、`workbench.public` 和 `site` 以 ASCII 冒号依次连接，作为 `TAOMNI_CEF_WORKBENCH_PIN` 构建 QA 桌面并检查构建身份。设置 `TAOMNI_CEF_WORKBENCH_SNAPSHOT` 为上一步的目录名。确认允许短时使用前台键鼠后才设置 `TAOMNI_QA_CEF_WINDOWS_OS_INPUT=1`。运行 native release 用例 `TC-BV2-WIN-005`，核对真实站点请求、画面、中文精确值、输入法恢复、退出、重启和再次访问。
4. 使用同一清单摘要构建 `windows-cef-local-qualification`，单独执行忽略的 `installed_engine_navigates` 测试，核对直连、代理、再直连的五份受控文档、进程回收以及关闭后的标记。它使用真实引擎和 SDK 会话，系统键鼠证据来自第 3 步。
5. 用 MSVC C++20 编译 `endpoint_trace.cc` 为 `bv2-endpoint-observer.exe`。先执行无参数对照，检查本机 TCP、两种 UDP 发送及不出网的 DNS 查询。再分别用 `--cef` 或 `--host` 观察引擎或隔离 QA 桌面宿主。收到 `ready` 后开始对应测试，全部进程退出再向观察器标准输入写入 `Q`。宿主观察从仓库根启动，限定 `qa-ui-auto-report/w<编号>/run-*/native-appdata` 下的已安装版本。不得把仅有端点采样、不可用的提供程序、丢失事件或未覆盖进程当作完整出口证明。

## 发布判断

Windows 事件中的 IPv6 UDP `connect` 与 UDP 实际发送分开统计。[Chromium 的主机解析器](https://github.com/chromium/chromium/blob/main/net/dns/host_resolver_manager.cc)在选择本地源地址时会创建数据报套接字并查询本地地址。即便匹配该探测地址，也要保留非回环记录和严格失败结果。观察器不记录包内容、查询名或其他进程的地址。内核网络事件不可用时必须报告覆盖缺口。

这条链路用于已安装候选的隔离验收。仍须分别验证操作系统出口、受控 HTTPS、正式目录与升级分发、完整桌面安装及各平台回归。保持 G-CEF-01 关闭。

## 2026-12-31 本机记录

Windows x64 本机，代码与用例版本 `4682a8fe1`。这次只使用私有 QA 模块包。两份自研程序均返回 `NotSigned`。完整基础包为 217,932,875 字节，升级包为 217,932,881 字节。Core 安装、篡改拒绝、升级、回退及原数据保留通过。安装测试不包含完整桌面安装程序。

| 核对项 | SHA-256 |
| --- | --- |
| 基础包及回退后激活的包 | `0c1b5a0d233683697475c97a4cc934d654ceaf52748a959d2969629721e32a81` |
| 升级包 | `c2803b00685d819bf89eb3465f45989fe173ae0d5583abc35a232a27b7a646ea` |
| QA 桌面 | `8b0435eb38b426fe2b1131848410479cf440db0851858c5f603f9ac3be488ca7` |
| TC-BV2-WIN-005 的 summary.json | `fbb06c0d09071cba1c6063f573ea8368ad2bbceff93cdadfd06997626165d155` |
| TC-BV2-WIN-005 的 runner_receipt.json | `f85b0ec8bb4f768c22daaba0710ad5a4ebc47960ce247e6c896d9fdbc09d1b1f` |

第一轮跨重启复开在第 35 步失败，空闲宿主持有旧的 `.cef-owner`。修复后关闭最后一页和重启后再次关闭均已释放占用标记。38 步均通过，站点依次收到 `/1`、`/2`、`/3` 和重启后的 `/1`。系统鼠标和输入法检查精确匹配 `x你好`，10 组按键完成，原布局已恢复。独立 SDK 会话连续通过 5 轮，累计回收 15 组引擎进程。

**独立网络检查未通过。** 回环正对照捕获 1 次 TCP 和 2 次 UDP 发送。工作台测试的 CEF 进程记录到 4 次匹配主机解析器的 IPv6 UDP 路由探测。直连、代理、再直连的独立测试记录到 3 次。两轮均未观察到 DNS 查询、AFD 数据报发送或 TCP/IP 层 UDP 发送。Kernel-Network 提供程序返回访问拒绝（5）。桌面宿主只有本地监听连接的发送记录，缺少观察器要求的主动连接证据。保留严格检查失败和独立的工作台通过结果，不能据此断言公网出口已验证。
