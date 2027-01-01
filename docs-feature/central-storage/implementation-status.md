# 集中存储第一期实现说明

本期交付统一存储库、飞书云盘适配、桌面端文件空间及 Notes 和 TOTP 加密同步。入口为 **设置 → 集中存储**。首次授权可独立于备份计划，已有的飞书连接也能复用。两台电脑可用同一远端文件夹与空间恢复码打开同一份文件历史。

[设计稿](../central-storage-design.md) · [实盘验证步骤](feishu-validation.md) · [完整验收计划](verification.md)

## 使用边界

- 新建空间默认加密。文件名、目录层次、版本元数据和内容在本机完成加密。原件空间允许有云盘权限的人看到每次上传的原名后缀并直接下载原始字节。两种空间均会暴露物理文件数量、近似大小和操作时间。保护方式固定，改变时需新建空间。
- 保存恢复码后再创建。新电脑在飞书授权后进入 `taomni-storage-v1-…` 子目录并选择“加入此文件夹”。恢复码仅在创建时展示，本机副本保存于系统凭据服务。恢复码持有者若同时获得云盘权限即可读取内容。丢失恢复码且失去已绑定设备会导致无法解密。
- “保存新文件”和“保存新版本”从系统选择器选取本地文件。下载副本只能写入新路径。可改名、移动、删除、查历史、恢复及显式解决并发分支。更新其他电脑上的文件后，使用“刷新”重新对账。恢复、改名和删除都会追加记录，旧数据仍占用空间。原件空间里的逻辑删除不会撤销云盘原件的读取权限。
- 本机按配置串行处理传输，可在设置中查看进度和取消。成功冻结后生成的待提交版本支持重启重试、下载本地副本和显式丢弃。发生冲突时，先导出本地副本，再决定如何处理。完成或处理所有本机暂存后才可以退出空间。退出保留远端文件。
- Notes 和 TOTP 各自使用独立加密空间，HOTP 继续留在原设备。编辑器直接保存和第三方插件接口待接入。OneDrive、Google Drive、MySQL 等 DBMS、SFTP 与 OSS 保留为后续适配任务。

## 迁移既有便签和 MFA

1. 在 **设置 → 集中存储** 选择已有飞书连接，或者在新电脑单独授权。共享连接沿用备份的授权和续期锁。已绑定连接只允许同一应用、租户与账号重新授权。如需换账号，应另加连接。原连接暂不可用时，文件空间的本机待提交版本仍可单独导出。
2. 确认本机重要数据已有独立备份，保存打开的编辑器草稿。MFA 需启用签名模块 0.1.4 或更高版本，旧版用户先完成原有的插件迁移与重启。解锁凭据库。首次配对需再次验证本机主密码，每台设备的主密码可以不同。
3. 在浏览云盘的目录下选择 **加密同步 → 便签与任务** 或 **MFA · TOTP**，新建同步空间，单独保管该空间的恢复码。另一台设备进入正确的 `taomni-sync-v1-…` 子目录，选择相同类型并加入。每种类型在本机只绑定一个空间。加密数据只在 Taomni 编辑。
4. “配对并预览”会保留本机绑定。先核对本机数量、上传变更、本地增删改和排除的 HOTP。可选“稍后处理”。首次合并前业务行保持不变。确认时会重读本机和云端状态，预览过期必须重新核对。涉及删除时需额外确认。已确认但未成功上传的批次会在下次预览时先重试。
5. 当前为手动同步。编辑后在本机预览并确认，再在其他设备执行同样操作。各端保有可离线访问的数据。解除配对保留业务行、远端历史和本机加密检查点。重新配对同一空间时，断开期间的编辑与删除仍会纳入预览。重置 MFA 会清空本机检查点、作废旧授权，需解除原配对后重新加入。

### 数据和故障处理

- 便签按稳定 ID 合并。正文和标题分开处理，日程和有序步骤各自整体处理。保留目标机来源、链接之外的附件、偏好及提醒已读状态。相同名称且颜色一致的标签取最小 ID 为代表，保留本机 ID 与关联。颜色不同时先在一端改名或统一颜色。
- TOTP 按同步空间内的种子与算法配置去重，保留已有本地 ID，新账户在目标宿主重新加密。同一设备内已存在重复种子和配置时暂停，先在 MFA 核对。HOTP、使用统计、排序和偏好留本机。切勿用真实密钥做验收。
- 同一字段冲突或删除与修改并发时，预览列出本机和云端候选。MFA 元数据脱敏。确认前整个批次暂停，用户可返回原设备检查内容。独立字段自动合并。历史记录保留在加密快照内，数据集暂未提供逐版本浏览与恢复界面。
- 上传失败后请从原绑定重新预览，保留恢复码和原目录。已知历史缺失时暂停写入，先在飞书恢复缺失的文件，避免在不完整基线上传播删除。未配对的新设备无法独自判别整个远端被回滚到某个完整旧状态。
- 每次有变更时追加一个加密快照。编码后单个 Notes 对象上限 64 MiB，TOTP 上限 3 MiB。并发分支最多 32 个，本机一次读取的快照总量最多 128 MiB。超限停止处理，保留本地数据。历史持续占用空间，首版不自动清理或覆盖旧版本。

## 调用与持久化

| 边界 | 实现位置 | 约束 |
|---|---|---|
| 后端契约 | [StorageProvider](../../src-tauri/crates/taomni-storage/src/provider.rs) | 按根目录注入适配器。必需能力为分页列举、追加和下载。上下文传递取消、截止时间、进度和写入保证。可选原生历史操作默认报 `UNSUPPORTED`。 |
| 不可变对象 | [ObjectStore](../../src-tauri/crates/taomni-storage/src/objects.rs) | 宿主注入根和命名空间，授予只读或追加权限。写前核对同名对象，写后按返回标识和摘要读回，超时或丢回执先重查。 |
| 版本服务 | [VersionedStore](../../src-tauri/crates/taomni-storage/src/versions.rs) 和 [Catalog](../../src-tauri/crates/taomni-storage/src/catalog.rs) | 先保存内容再发布加密版本记录。操作 ID 同时标识版本。父版本集合确定当前分支，恢复追加新记录。已见版本消失、内容缺失、记录校验失败或基线变化会阻止不安全的写入。 |
| 密钥与内容 | [SpaceKey](../../src-tauri/crates/taomni-storage/src/crypto.rs) | 每个空间使用独立随机密钥。元数据与内容分开派生密钥，内容按 1 MiB 分块认证加密。下载先校验传输摘要，再核对解密后的长度与摘要。 |
| 飞书 | [Feishu](../../src-tauri/crates/taomni-storage/src/feishu/mod.rs) | 使用授权用户的 Drive 文件接口。小文件整传，超过 20 MiB 的线上数据按服务端分片策略传输。断点保存在本机，下载校验 Range 和 Content-Range。 |
| 数据集 | [同步库](../../src-tauri/crates/taomni-sync/src/lib.rs)、[协调器](../../src-tauri/src/storage/datasets.rs) | 不可变密文快照、已见版本集合、字段修订和删除标记。业务表与加密检查点同事务更新。待发密文按操作 ID 重试，读回成功后才确认。 |
| 业务所有者 | [Notes](../../src-tauri/src/notes/sync.rs)、[MFA](../../src-tauri/plugins/mfa/src/sync.rs) | 前者仅处理 notes.db。后者通过独立 DatasetSync 操作和签名宿主使用本机固定密钥，通用插件调用拒绝 sync/。MFA 的系统凭据项仅保存由本机 Vault 包装的配对授权。 |
| 桌面宿主 | [storage](../../src-tauri/src/storage/mod.rs) 和 [命令入口](../../src-tauri/src/commands/storage.rs) | 仅主窗口可调用。复用飞书设备授权、凭据刷新锁和代理解析。连接绑定应用、租户与账号。代理可选跟随应用、独立配置或直连。文件由原生对话框选择，大文件不经过 JSON。 |
| 前端 | [客户端](../../src/lib/storage.ts) 和 [设置面板](../../src/components/settings/storage/StoragePanel.tsx) | 用 `storage_status`、`storage_connect`、`storage_new_code`、`storage_run` 和 `storage_cancel` 五个命令承载类型化动作。浏览器替身仅供测试。 |

本机 `storage-control` 与 `backup-control` 同级，按配置隔离。`spaces.json` 保存空间绑定和代理，`objects/` 保存可重建缓存、已见版本下界及待提交数据，`transfers/` 保存传输检查点。原件模式的本机暂存也可能包含明文。勿直接删除整个目录来清理缓存。原有备份目标与还原格式保持不变。

## 飞书版本模式

| 能力 | 当前行为 |
|---|---|
| 当前内容、历史版本、删除和恢复 | 采用托管历史。独立内容文件配合加密版本记录。新客户端可重新构建目录。 |
| 并发写 | 过期基线报 `STALE_BASE`，同时完成的写保留分支。要求强原子性的请求返回 `UNSUPPORTED`。保留历史的成本随版本数增加，列表查询依赖云盘目录分页。 |
| 飞书普通文件原生版本 | 提供普通上传和分片上传两项显式诊断，只操作独立合成文件。尚无跨设备、丢回执和长期保留保证，正常保存继续用托管历史。 |
| 实盘范围 | [测试清单](feishu-validation.md) 单列用户授权、云盘权限、系统凭据服务、原件可见性、跨账号和大文件续传。回环测试与浏览器结果不能证明真实租户行为。 |

## 复核

在 `src-tauri/` 运行 `cargo test -p taomni-storage --locked`、`cargo clippy -p taomni-storage --all-targets --locked --no-deps -- -D warnings`、`cargo fmt -p taomni-storage --check` 和 `cargo check -p taomni --lib --locked`。回环服务覆盖 HTTP 鉴权重试、目录分页、分片恢复、下载范围异常、丢回执、权限与配额、限流取消，以及三个独立客户端重建两种模式的文件历史。

在仓库根目录运行 `pnpm build`、`pnpm exec vitest run src/components/settings/storage/StoragePanel.test.tsx src/components/settings/RemoteBackupPanel.test.tsx src/components/settings/SettingsPanel.test.tsx src/components/settings/settingsSearch.test.ts`。托管用例为 `TC-SYNC-008`、`TC-SYNC-009`、`TC-STORAGE-001` 和两个 `TC-UIC-DLG-storage-…`。另分别在 Linux、Windows 和 macOS 隔离调试版 QA 配置运行 `TC-STORAGE-002`，核对真实文件选择器、凭据服务、模拟授权续期和恢复后的文件摘要。只用合成数据执行真实飞书验证。

数据集单元测试可运行 `cargo test --locked --lib -p taomni-sync -p taomni-plugin-mfa` 和 `cargo test --locked --lib -p taomni -- notes::sync:: storage::datasets:: storage::connection:: backup::feishu::`。界面验证见 TC-STORAGE-003、TC-STORAGE-004、TC-STORAGE-005、TC-MFA-013 和 TC-MFA-014。签名宿主和旧库迁移交给 QA Signed MFA Installation 工作流。
