# R86–R88 · 本机配置与 Provider 准入

## R86 · Windows 私有配置迁移（TASK-03、06、07c）

仅处理可信私有目录中的 `orchestration.writer.lock`、`orchestration.db` 和三个 SQLite 日志文件。先关闭 Taomni，保留受保护备份。匹配版本的 CLI 预览命令为

```powershell
taomni-cli orchestration profile-privacy --profile-dir C:\Disposable\Taomni --json
```

核对 files 后，在 `--json` 前添加 `--confirm-review <review>`，替换为本次摘要。不会连接 Core，不读取数据库内容。预览绑定目录、文件身份、大小、时间戳和待修改 ACL。执行阶段重新独占打开所有已存在的目标，按句柄复核，任何预检失败均不写入。仅限当前 SID 所有、本人已有完全控制且外部用户至多只读的文件。链接、外部可写、非标准权限、无主库的日志和忙碌状态拒绝。不会改变共享根目录或其他模块权限。

文件级收紧后复核受保护 DACL。中途失败可能已经收紧部分文件，返回状态 6，需重新预览，禁止回退宽权限。旧系统可能已经泄露过可读内容，修改权限不能消除历史风险。共享根目录和无法证明原数据完整性的恢复路径仍待开发。

CLI 单元 23 项通过。CLI 与 profile-locks 含测试的 Windows x64 MSVC、GNU、macOS arm64 类型检查通过。TC-AGENT-013 和 qa-orchestration.yml 已登记实际 Windows ACL、文件占用、硬链接、过时确认及恢复检查。B-WIN、B-QA-HOSTED 缺匹配 CLI 进程、ACL 前后对照、WAL 重开和真实运行结果。
