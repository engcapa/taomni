# R86–R88 · 本机配置与 Provider 准入

## R86 · Windows 私有配置迁移（TASK-03、06、07c）

仅处理可信私有目录中的 `orchestration.writer.lock`、`orchestration.db` 和三个 SQLite 日志文件。先关闭 Taomni，保留受保护备份。匹配版本的 CLI 预览命令为

```powershell
taomni-cli orchestration profile-privacy --profile-dir C:\Disposable\Taomni --json
```

核对 files 后，在 `--json` 前添加 `--confirm-review <review>`，替换为本次摘要。不会连接 Core，不读取数据库内容。预览绑定目录、文件身份、大小、时间戳和待修改 ACL。执行阶段重新独占打开所有已存在的目标，按句柄复核，任何预检失败均不写入。仅限当前 SID 所有、本人已有完全控制且外部用户至多只读的文件。链接、外部可写、非标准权限、无主库的日志和忙碌状态拒绝。不会改变共享根目录或其他模块权限。

文件级收紧后复核受保护 DACL。中途失败可能已经收紧部分文件，返回状态 6，需重新预览，禁止回退宽权限。旧系统可能已经泄露过可读内容，修改权限不能消除历史风险。共享根目录和无法证明原数据完整性的恢复路径仍待开发。

CLI 单元 23 项通过。CLI 与 profile-locks 含测试的 Windows x64 MSVC、GNU、macOS arm64 类型检查通过。TC-AGENT-013 和 qa-orchestration.yml 已登记实际 Windows ACL、文件占用、硬链接、过时确认及恢复检查。B-WIN、B-QA-HOSTED 缺匹配 CLI 进程、ACL 前后对照、WAL 重开和真实运行结果。

## R87 · 会话首次归属（TASK-07c、14、21a）

Linux 在取得写锁并确认派发代次后核对签名登录源和进程实际 HOME 中的凭据副本。副本内容变化、丢失、换成链接或权限不合格时，拒绝给新会话绑定原计费身份。沿用已签名的有效期、实例代次、账户及初始预留约束。没有把身份核验当作实时凭据撤销通道。仍需账户管理、自动轮换、撤权中止在途网络与真实登录验证。

## R88 · ACP v2 显式选择（TASK-10）

生产 supervisor 接受 `acp-v2` 或 `acp-v2:<model>`，必须由宿主显式配置绝对路径的 `TAOMNI_ORCH_ACP_BIN`，之后仍经过受管启动检查。没有配置时在构造进程前失败。协议握手必须返回 v2，不回退 v1。驻留跟进按实际协商版本检查适配器。原 `ACP · Gemini` 默认 v1，`acp-v2-preview` 继续拒绝。未把预设升级为已验证。指定路径本身不证明供应商版本可信，真实版本准入、后台实体重连、PTY、MCP 接续与跨平台进程隔离仍需开发。

R85、R87、R88 连同既有定向 Rust 单测共 127 项通过。TC-AGENT-030、033 保留真实供应商和跨进程验证，qa-orchestration.yml 要求对应的具名测试结果。B-PROV 缺受控独立登录、真实 v2 回合和重启证据。B-QA-HOSTED 缺同源三端授权执行。未调用真实外部对象。
