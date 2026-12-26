# SSH 远端执行器部署契约

适用于 TASK-24a / R5-04、R5-08、R11。桌面 Core 提供 SSH 客户端与执行回执管理。远端主机需独立部署兼容 `taomni-remote-exec.v1` 的服务程序，桌面安装包不安装该程序。当前验证使用回环测试服务，跨机验收仍待受信测试环境。

## 部署准备

1. 在目标机准备受限非管理员账号、隔离工作树根目录和执行器。账号只能访问授权工作区。将执行器置于受信绝对路径，或确保受限账号的非交互 PATH 能找到默认命令 `taomni-remote-exec`。命令行使用 POSIX 单引号转义。
2. 通过可信渠道取得目标 SSH 主机公钥的 `SHA256:…` 指纹。为该账号授权专用公钥，在桌面 Vault 中保存对应私钥。客户端使用 `decode_secret_key(..., None)`，不支持交互输入私钥口令。面板只填写 `vault:<id>` 引用，禁止粘贴私钥。
3. 桌面用户解锁 Vault，开启 SSH 环境开关，登记环境 ID、地址、端口、受限账号、主机指纹、远端工作树根、Vault 引用与执行器路径。首次执行前 Core 先校验主机指纹，再探测版本。指纹变化冻结环境。存在未确认停止的执行时不得修改环境绑定。

## Linux 参考实现

[remote_exec.py](../../scripts/remote-executor/remote_exec.py) 供独立 Linux 测试机部署。要求 Python 3.10+、systemd 用户管理器、统一的 cgroup v2 层级、独立非管理员账号和持久 HOME。需确保退出 SSH 后用户管理器仍运行，远端和桌面时钟已同步。

1. 管理员将脚本部署到 `/usr/local/bin/taomni-remote-exec` 并设为可执行。脚本、映射文件、任务程序及其上层目录须由 root 持有，组和其他用户不可写。路径必须是规范绝对路径。
2. 配置 `/etc/taomni/remote-exec.json`。以下示例程序只检查指定目录是否存在。将键替换为已批准的实际任务 ID，使 `root` 与 Core 登记值一致。

```json
{
  "root": "/srv/taomni/qa",
  "tasks": {
    "task-replace-with-approved-id": ["/usr/bin/test", "-d", "/srv/taomni/qa"]
  }
}
```

3. 为专用公钥设置 `restrict,command="/usr/local/bin/taomni-remote-exec --forced"`，禁用其他登录途径。强制入口按 POSIX 参数规则解析 `SSH_ORIGINAL_COMMAND`，只接受配置路径或默认程序名及五个公开子命令。探针成功仅说明能连接用户管理器并读取映射。
4. 任务只接受管理员审核过的固定参数数组，不插入请求参数。任务与执行器使用同一账号，禁止映射不可信构建脚本、交互式解释器、任意命令或可修改回执库的程序。隔离不可信代码仍需独立 VM 或沙箱。
5. 状态位于 `~/.local/state/taomni-remote/jobs.sqlite`，目录权限 0700，必须在工作树外。SQLite 在启动前登记执行 ID、命令 ID、Run、任务、Dispatch、epoch 和配置摘要。任务由独立 systemd 用户服务运行，标准流不带回任务内容。到期和停止时监控进程终止主任务，systemd 按控制组回收子进程。单个服务有 24 小时硬上限，续租不可超过该上限。
6. `stop` 是停止请求。若尚未取得退出码及空控制组证明，回执保持 `stopped=false`，需继续按原执行 ID 对账。启动响应丢失时支持仅凭执行 ID 查询。监控进程意外退出、用户管理器消失、启动阶段中断等情况可能永久缺少证明，应隔离并由管理员调查，不能靠重启、超时或删除记录解除。

本地协议与持久化测试使用 `python3 -B -m unittest discover -s scripts/remote-executor`。这些测试不启动 systemd 服务或 SSH 连接。仍需在一次性 Linux 目标演练强制命令、真实启动、断连、续租、超时、后代进程清理与重启。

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
