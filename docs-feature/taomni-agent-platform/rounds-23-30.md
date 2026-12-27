# Agent 平台 R23–R30 接续开发台账（P0–P2）

2026-12-27 · `feat/agent-platform-design` · 开工 HEAD `91be7244e`，工作树干净。
依据 [总方案](../taomni-agent-platform-design.md)、[详细设计](../taomni-agent-platform-detailed-design.md)、
[交付任务与 AC](delivery.md)、[R22](round-22.md) 和 [R17–R21](rounds-17-21.md)。总方案当前没有编号 §16；功能范围用 §14、附录 C 和 delivery 中的 TASK/AC 核对。
不推送、不派发工作流、不发布、不使用真实个人凭据或外部写权限。P3 不扩展。

每轮只将确实接入生产调用链的行为列为代码实现，把本机单元/静态验证、托管验收和发布分别记录。历史验证不能替代本轮 SHA 回执。

## R23 · 执行底座与安全隔离（TASK-01–08、11）

| 核查项 | 实施与保留边界 | 验证入口 |
|---|---|---|
| 单写者 | `WriterLease` 抽为独立模块。打开不截断、不跟随最终路径链接，拒绝非普通对象；Unix 核对所有者、写权限、链接数量、打开句柄与命名 inode；Windows 打开 reparse point 并拒绝该类型、持有期间不共享删除。旧安全普通文件仍可加锁。失败不删除/修正其他文件 | `orchestration::writer_lease`、bootstrap 与 P0a 原有读写分离单测、TC-AGENT-013（重启后再保存） |
| Windows IPC | 先成功创建排他首管道才发布 discovery，同一个 listener handle 复用、停止前有界等待读取回执；拒绝远端与其他登录 session。失败不发布错误地址，取消后按实例移除 discovery。未获得实际跨 SID、登录态 ACL 或签名身份的运行证明 | `listener_win` 便携帧测试；Windows 托管 `native_pipe_publishes_only_live_endpoint_and_reuses_first_instance`（不在 Linux 执行） |
| CLI | 读取有界普通 discovery 文件，核对协议、传输类型、私有 Unix socket 与 peer UID、Windows 本机实例管道与 session 后才发送 lease。Unix 请求证明仅首次写入私有 UID 目录，不覆盖或修复旧路径；Windows 暂停不具 ACL 证明的可选本地证明缓存，真实跨终态回执证明仍未接入 | `taomni-cli` 单测、既有 Linux UDS/CLI 托管负例矩阵；Windows 托管探针 |

本轮新增的锁、transport 和 listener 不改变线命令/API 或 UI 控件；沿用 `TC-AGENT-013` 的 F-WS-6、reset_db、native 模式以及原 policy/dependencies，增强重启后的实际写断言；无需变更受保护 testid catalog。全部旧用例保留。

本地：writer lease 单测 2/2，CLI 8/8，Node 22.18.0 / pnpm 10.30.0 的 `check:refactor`（68 条线命令、空 UI lint baseline）通过。QA `audit --gate` 通过，013/MOBILE-003 native-release 计划生成，workflow run 块经 YAML 与 `bash -n` 校验。未执行托管 Windows 探针或任何 browser/native 用例；本轮新增 Windows 路径尚未完整跨目标编译。

**剩余开发缺口（不等于仅缺环境）**：Windows AppContainer/目录完整 ACL/可信服务程序身份，macOS 可靠文件与网络约束，Linux 受控目的端联网中介，跨终态原请求证明、完整三端隔离与恢复链。未证明的 Provider 组合仍 fail-closed；Job/进程组/登录 session 不等价于完整隔离或人类身份。Spike D1–D7、单槽/DAG、孤儿及还原既有实现需同 SHA 托管回执，未经验证不得签收。
