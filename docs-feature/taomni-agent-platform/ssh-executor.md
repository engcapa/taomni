# SSH 远端执行器部署契约

适用于 TASK-24a / R5-04、R5-08。桌面 Core 提供 SSH 客户端与执行回执管理。远端主机需独立部署兼容 `taomni-remote-exec.v1` 的服务程序，桌面安装包不安装该程序。当前验证使用回环测试服务，跨机验收仍待受信测试环境。

## 部署准备

1. 在目标机准备受限非管理员账号、隔离工作树根目录和执行器。账号只能访问授权工作区。将执行器置于受信绝对路径，或确保受限账号的非交互 PATH 能找到默认命令 `taomni-remote-exec`。命令行使用 POSIX 单引号转义。
2. 通过可信渠道取得目标 SSH 主机公钥的 `SHA256:…` 指纹。为该账号授权专用公钥，在桌面 Vault 中保存对应私钥。客户端使用 `decode_secret_key(..., None)`，不支持交互输入私钥口令。面板只填写 `vault:<id>` 引用，禁止粘贴私钥。
3. 桌面用户解锁 Vault，开启 SSH 环境开关，登记环境 ID、地址、端口、受限账号、主机指纹、远端工作树根、Vault 引用与执行器路径。首次执行前 Core 先校验主机指纹，再探测版本。指纹变化冻结环境。存在未确认停止的执行时不得修改环境绑定。

## 命令与回执

每条命令以退出状态 0 和 stdout 上的一个 JSON 对象报告成功。对象均须包含 `"contract":"taomni-remote-exec.v1"`，业务日志走 stderr。除 probe 外均回显 `remoteExecutionId`。传入 `--cmd-id` 时同时回显匹配的 `remoteCommandId`。时间戳采用 Unix 毫秒。

| 子命令及参数 | 必需的额外回执与行为 |
|---|---|
| `probe --contract <版本>` | `ready: true`。仅检查部署和契约，不启动任务 |
| `start --exec-id <E> --run-id <R> --task-id <T> --dispatch-id <D> --epoch <N> --expires-ms <M> --root <目录>` | `started: true`、非空 `remoteCommandId`。按 E 持久幂等，校验租约与目录。远端按授权任务映射执行，协议不传任意脚本 |
| `renew --exec-id <E> --cmd-id <C> --expires-ms <M>` | `renewed: true`、`expiresAtMs` 等于 M。拒绝复活失效租约 |
| `status --exec-id <E> [--cmd-id <C>]` | 布尔值 `stopped` 和非空字符串 `evidence`。已停止时附受管进程的整数 `exitCode` |
| `stop --exec-id <E> [--cmd-id <C>]` | 回执与 status 相同。只有确认受管进程及子进程已退出后才能报告停止 |

Core 在发送 start 前登记 E。远端需支持丢失启动响应后仅凭 E 查询或停止，禁止因此再次启动。默认租约 15 分钟，上限 60 分钟。远端负责到期回收，客户端不会仅凭时间推断已停止。探测失败且未发送 start 时可修复配置后重试。发送后断线、超时、重启或证明不匹配时，通过 `ssh.exec_reconcile` 查询或请求停止，保留原执行身份直至有可信凭据。不要手动删除数据库记录以解除阻塞。

实现与回归见 [传输](../../src-tauri/src/orchestration/p3_ssh_transport.rs)、[执行状态](../../src-tauri/src/orchestration/p3_ssh_exec_store.rs)、[生产装配测试](../../src-tauri/src/orchestration/r5_p1_usage_ssh_prod_tests.rs)。实机验收需保存版本、脱敏执行 ID、指纹校验、响应丢失及重启恢复、续租、停止证据与远端资源回收记录。
