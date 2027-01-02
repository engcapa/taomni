# Taomni 集中存储与多客户端同步设计

> 后续设置与调度方案见 [V3 设置与自适应同步设计](central-storage-settings-v3-design.md)。按存储类型和连接管理项目，独立码与统一码可共存，现有绑定不自动迁移。

**建议把集中存储做成 Taomni 核心的共享服务，第一期只接飞书云盘。** 普通文件、插件附件和工程快照可以直接保存字节、查询历史、读回指定版本和恢复。Notes 与 MFA 在同一存储层上同步加密变更，继续使用本地数据库。未来接入 OneDrive、Google Drive、MySQL 等 DBMS、SFTP 或 OSS 时，调用方保留同一套接口。

**飞书版本能力的取舍**　优先验证飞书能否可靠返回版本号、按该版本读回原始字节，并支持跨客户端访问。满足条件时让飞书保存历史内容，Taomni 只维护必要的版本关系和目录。不能证明这些条件时，用不可变文件和版本清单提供相同的操作。两种方式都将恢复保存为新版本，保留原有历史。

> V2 设计稿。统一存储层、飞书适配、普通文件及 Notes 和 TOTP 手动同步已进入实施，详见[第一期实现说明](central-storage/implementation-status.md)和[实盘验证步骤](central-storage/feishu-validation.md)。基线为 `main` 与 `origin/main` 的 `164a0e52216776c7280ed1e6ad6a4ba4e353acea`。适用于 Windows、macOS、Linux 的 Tauri 桌面客户端。文中区分仓库事实、已确认范围、设计建议和需要真实服务验证的条件。

![统一存储服务向普通文件、插件和同步提供同一后端契约](central-storage/architecture.svg)

## 1. 范围与用户结果

| 对象 | 集中存储的内容与操作 | 仍由本机管理 |
|---|---|---|
| 普通文件 | 文本、PDF、图片、压缩包等任意字节流。按空间选择默认加密或原件可下载。可以在另一端打开、另存、查历史、恢复和处理并发版本 | 本地路径、未保存缓冲区、缓存和原有本地历史。首期不自动同步整个本地目录 |
| 其他模块 | 可直接保存带版本的对象，如附件、模板、工程快照。只需一次写入的资源可使用不可变对象接口 | 业务格式、编辑逻辑、是否需要多副本合并及授予的访问范围 |
| Tao Notes | 已保存的标题、Markdown 正文、任务属性、归档、置顶、步骤、标签和关联 | 未保存草稿、窗口和主题、筛选、提醒确认、来源会话与本机路径 |
| MFA 验证器 | 用户单独启用的 TOTP 数据集，含账户、种子密钥、算法参数、分组、备注和置顶 | HOTP 整个账户及计数器、即时验证码、使用统计、手动排序、界面偏好 |
| 存储与账号 | 各设备选择同一目标空间，用独立凭据访问 | 登录令牌、连接密码、代理、Vault 主密码、本机数据密钥、任务进度 |

- **用户已明确**普通文件按空间选择保护方式，默认加密，可选择保留原件。只在 Taomni 中编辑 Notes。便签在飞书云盘中以密文保存，无法直接在飞书里查看正文或编辑为飞书文档。MFA 首版同步 TOTP 账户及密钥，HOTP 留在原设备。
- **设计假设**先服务同一用户的多台桌面设备，采用最终一致性。两台电脑都在线时仍可能短暂看到不同版本。首期无需自建 Taomni 服务，暂不提供多人权限分级、多人实时协同、跨云双写或移动端独立副本。
- **多端可恢复**　远端保留足以校验和重建的历史，空白客户端能重新打开文件或重建所选数据集。本地事务成功只表示“已保存到本机”。远端读回验证后才显示“已上传”，其他电脑各自拉取后才算本机已同步到已知进度。
- **同步与备份同时保留**　同步会传播已确认的删除，备份用于回到历史时点。用户可以只启用其中一种。保持 `.taobak` 的范围、独立密码、历史版本和重启恢复流程。

**示例**　电脑 A 离线修改“发布清单”的正文，电脑 B 将它置顶并改了截止日期。重连后两端都看到新正文和新日期。若 B 也改了正文，两边都能比较两个版本。此时其他便签继续同步。A 新增一个 TOTP 后，B 解锁自己的 Vault 即可在本机计算验证码，无需从飞书获取每一次验证码。

## 2. 现状与改造点

以下为基线源码所示行为，未连接真实服务。代码链接指向当前仓库。

| 入口与依据 | 已有能力 | 对设计的约束 |
|---|---|---|
| [编辑器保存](../src/components/editor/workspace/controller/openBufferSave.ts)、[字节编码](../src-tauri/src/workspace/viewer_io.rs)、[另存](../src-tauri/src/notepad/file_ops.rs) | 已有原始字节、编码与 BOM 处理、本地期望摘要、原子写和路径限制 | 远端保存取同一份已冻结字节，单独跟踪版本与回执。禁止将云端 token 伪装成本地路径或绕过本地写保护 |
| [本地历史](../src-tauri/src/local_history.rs)、[WorkspaceFs 试验](../src-tauri/src/workspace_fs.rs)、[对象存储会话](../src-tauri/src/objectstorage/session.rs) | 本地文本历史按路径存储，限 50 版、7 天和 2 MiB 快照。WorkspaceFs 尚非生产入口。S3 / Azure 会话服务文件浏览 | 远端版本需要跨设备稳定的对象身份、二进制流和独立保留策略。可提取连接与传输代码，不能依赖窗口会话或本地历史目录重建 |
| [Notes IPC](../src/lib/notes.ts)、[Rust 命令](../src-tauri/src/notes/commands.rs)、[表结构](../src-tauri/src/notes/db/schema.rs) | Tao Notes、悬浮窗和 Workspace 共用 `notes.db`。支持搜索筛选、Markdown 内容、任务、步骤、标签、提醒与偏好。笔记 ID 是 UUID，时间以秒为单位 | 保留本地 SQLite 和现有 IPC。不能把 `updated_at` 当版本号，也不能仅监听窗口事件 |
| [内容保存](../src-tauri/src/notes/db/content.rs)、[元数据](../src-tauri/src/notes/db/metadata.rs)、[步骤](../src-tauri/src/notes/db/steps.rs)、[AI 操作](../src-tauri/src/deepseek_app/action_runner.rs) | 正文按期望标题和正文做条件更新，任务按 patch 写，步骤整表替换，删除会级联。AI 创建与撤销直接调用 DB 层 | 统一在 DB 写事务记录变更。保留缺省与显式清空的区别，删除前记下同步身份 |
| [跨窗口通知](../src/lib/notes/notesChanges.ts)、[订阅](../src/components/notes/useNotesContentSync.ts)、[草稿](../src/stores/notesContentRecovery.ts) | `taomni://notes-changed` 触发同机重读，主窗和悬浮窗分开保存草稿 | 远端应用成功后走同一刷新路径。保留未保存输入，批量导入避免每行都刷新全目录 |
| [MFA 清单](../src-tauri/plugins/mfa/module.json)、[调度](../src-tauri/src/mfa/backend.rs)、[所有权](../src-tauri/src/mfa/ownership.rs) | 当前稳定版插件 0.1.3 有签名宿主和前端，生产路径按迁移状态选择所有者。插件持有 `plugins/mfa/data/mfa.db`，旧版根目录 `mfa.db` 仍有兼容路径 | 以清单及运行代码为准，插件 README 内的 M0 描述已过时。旧数据先完成现有迁移，核心同步服务不另开 MFA 数据库 |
| [MFA 命令](../src-tauri/plugins/mfa/src/commands.rs)、[引擎](../src-tauri/crates/taomni-mfa-engine/src/operations.rs)、[存储](../src-tauri/crates/taomni-mfa-engine/src/store/accounts.rs)、[授权](../src-tauri/src/plugin/mfa_calls.rs) | 手动、URI、二维码及迁移批量导入，去重、分组、排序、复制、导出，支持 TOTP / HOTP。种子用本机 Vault 固定项 `mfa.data-key-v1` 对应的密钥加密，关联数据绑定账户 ID。导出要重新验证主密码并取得单次授权 | 本机指纹依赖本机密钥，无法跨机比较。现有新增函数生成新 ID。要增加保留同步身份的专用写入方法，不能循环调用明文导出接口 |
| [备份接口](../src-tauri/src/backup/provider.rs)、[飞书 Drive](../src-tauri/src/backup/feishu/mod.rs)、[备份范围](../src-tauri/src/backup/range.rs) | `DestinationProvider` 面向整份归档。当前实现仅本地和飞书。飞书按 `taomni-backups-v1/<设备>/<计划>/current.taobak` 组织，支持版本探测、上传和回读校验。备份 MFA 时要求包含 Vault | 整包覆盖适合恢复，无法表达多台设备对单条记录的独立修改。新增独立文件和同步命名空间，不复用 `current.taobak` 或“恢复”操作 |
| [连接](../src-tauri/src/backup/feishu/auth_connect.rs)、[设备授权](../src-tauri/src/backup/feishu/device_flow.rs)、[刷新](../src-tauri/src/backup/feishu/auth.rs)、[系统凭据](../src-tauri/src/backup/credentials.rs) | 可复用已有应用配置或注册应用，Taomni 自己做设备授权。按连接加锁刷新，系统凭据库分块存取。当前授权与 `BackupTarget`、`BackupJobs` 绑定 | 下沉通用连接和 Drive 传输能力。共用连接时只允许一个刷新所有者，删除备份计划不能顺带删除文件或同步使用的凭据 |
| [移动端飞书适配器](../src-tauri/src/mobile/im_adapter/mod.rs)、[配置](../src-tauri/src/mobile/im_adapter/config.rs) | 独立长连接机器人，通过 `open_id + chat_id` 绑定操作身份，使用 Vault 的应用凭据引用 | 保持独立。不开机器人也能同步，机器人无权读取同步数据或接收恢复码 |

相关背景见[统一备份](unified-backup-design.md)、[原生飞书连接](unified-backup/feishu-native-auth-design.md)、[Notes 工作区](notes-workspace-design.md)和[MFA 原设计](mfa-authenticator-design.md)。本次扩展原有的单机边界。

## 3. 统一存储层与版本控制

### 3.1 各类业务如何选择接口

| 要做的事 | 调用链 | 调用方保留的职责 |
|---|---|---|
| 保存 PDF，跨端查历史 | `FileService → VersionedStore → StorageService` | 选择位置、提交原始字节、展示冲突。文件层管理逻辑目录、名称与另存 |
| 保存模板或插件对象 | `VersionedStore → StorageService` | 传对象标识、版本前提和内容流，无需文件路径、业务库或同步引擎 |
| 只追加一次的资源 | `ImmutableStore → StorageService` | 自己保存对象引用和处理可达性。不会为每个分块再生成一套历史 |
| Notes / MFA 离线合并 | `DatasetAdapter ↔ SyncEngine → ImmutableStore → StorageService` | 数据所有者管理事务、加密、字段冲突和删除。同步引擎存放不可变批次与检查点 |
| 已有整包备份 | 保留 `DestinationProvider`，复用底层 `ConnectionService` 和 Drive 传输 | 保留计划、归档格式和原有恢复流程。首期不迁移既有备份 |

Rust 核心在 `src-tauri/src/storage/` 下分开实现 `connections`、`scope`、`jobs`、`provider`、`versions`、`files` 和 `providers/feishu`。存储层不依赖 Notes、MFA、同步引擎或备份计划。通用对象与文件服务均可独立测试，无需启动业务插件。后端只接触受限的键、字节流与能力请求。

- **授权与范围**　`Connection` 是本机授权，`Location` 是该连接下选定的目录、桶前缀或数据库范围。`spaceId` 标识远端空间，`namespaceId` 标识空间内单独授权的用途。核心按 profile、所有者、操作集、空间、命名空间和绑定代次发放短时 `Grant`。每个命名空间创建时限定为文件、版本化对象、不可变资源或同步日志。只返回获准的接口，不能通过底层追加权限改写版本清单或绕过文件空间的保护策略。调用方不能拼接服务器路径、URL 或 SQL，也拿不到 OAuth 凭据。各客户端独立授权到同一空间。
- **标识**　`objectId` 在命名空间内稳定，改名与移动不变。`versionId` 标识一次已提交修订。逻辑路径只供查找。后端的 `file_token`、ETag、原生版本号和分页游标作为不透明定位信息，仅适配器解释。换后端时保留逻辑 ID。摘要用于校验字节，同内容的两次保存仍可拥有不同版本。
- **插件边界**　官方插件通过 `taomni-plugin-api/sdk` 的限权宿主服务取本模块对象。拟分 `storage.read / storage.write / storage.history / storage.restore` 权限，由核心校验清单、签名、实例与命名空间。授权由调用上下文产生，拒绝自报身份和跨模块引用。MFA 的专用授权保持独立。禁用或卸载立即撤销句柄和任务，云端数据保留。

### 3.2 接口草案

以下为语义签名。`StorageService.open` 返回受限句柄。应用只见逻辑接口，适配器实现 `StorageProvider`。所有 I/O 都携带上下文，含任务、取消、截止时间和进度。版本服务接收完整对象的内容流和元数据。代码块列出各用途可提供的接口全集，实际句柄按授权裁剪。

```text
StorageService.open(grant, locationId, spaceId, namespaceId) -> ScopedStorage
  .files     -> FileService
  .versions  -> VersionedStore
  .objects   -> ImmutableStore

FileService
  list(prefix, cursor?)                       -> Page<Entry>
  lookup(path)                                -> Entry | NameConflict | Missing
  saveAs(path, source, operationId)            -> Commit    // 新 ID，含另存副本
  move(objectId, path, expectedHeads, opId)    -> Commit    // 同空间移动或改名
  open(objectId, selector, range?)             -> PinnedStream

VersionedStore
  stat(objectId)                              -> Metadata, heads[], state
  create(objectId, source, metadata, opId)     -> Commit
  save(objectId, source, expectedHeads, opId)  -> Commit
  history(objectId, cursor?, limit)            -> Page<Version>
  read(objectId, At(versionId) | Current, range?) -> PinnedStream
  restore(objectId, from, expectedHeads, opId) -> Commit
  remove(objectId, expectedHeads, opId)        -> Commit    // 逻辑删除
  resolve(objectId, heads, choice, opId)       -> Commit
  status(opId)                                -> Commit | Pending | Unknown

ImmutableStore / StorageProvider 必需
  capabilities(scope, request)                -> Capabilities
  list(prefix, cursor?)                       -> Page<ObjectRef>
  read(ref, range?)                           -> ByteStream
  append(key, digest, source, opId)            -> Stored(ref) | Exists(ref) | Unknown
  reconcile(key, digest, opId)                -> Verified(ref) | Absent | Ambiguous

StorageProvider 可选扩展
  writeRevision(ref?, source, precondition, opId) -> NativeReceipt | Unknown
  readRevision(ref, nativeVersion, range?)     -> ByteStream
  listRevisions(ref, cursor?)                  -> Page<NativeRevision>
  reconcileRevision(ref?, opId, digest)        -> NativeReceipt | Absent | Ambiguous
  restoreAsNew(ref, nativeVersion, guard, opId) -> NativeReceipt | Unknown
```

- `Commit` 返回 `objectId, versionId, observedHeads, disposition, verifiedBytes`。`disposition` 区分已验证和已保留并发分支。排队或结果未知时返回任务状态，不签发成功回执。恢复前必须校验来源版本和字节摘要。`PinnedStream` 返回实际版本、长度与流，续读不得切换到不同版本。
- `ObjectRef` 带逻辑键、根内定位符、长度与可选修订。枚举保留同名候选，核对时检查根、键与摘要。`Exists` 必须校验，不能根据名称推定成功。底层缺少唯一键时只保证逻辑幂等，允许同摘要物理副本。`Absent` 要有确定证据，列举暂时缺项归 `Ambiguous`。
- `Capabilities` 区分可用、不可用、未验证，按连接身份、权限、根、对象种类、大小和上传方式计算。还包含最大对象和分块大小、可恢复上传、Range、增量游标、条件创建、原子条件更新、版本保留与安全清理。首期必需完整分页、可发布新对象、读取和结果核对。未验证的可选能力一律不承诺。
- 共享错误含 `NOT_FOUND / NAME_CONFLICT / STALE_BASE / MULTIPLE_HEADS / VERSION_UNAVAILABLE / UNSUPPORTED / RESULT_UNKNOWN / INTEGRITY`。鉴权、配额、限流与取消独立报告。调用者显式要求强条件写或排他创建时，缺乏后端原子保证就返回 `UNSUPPORTED`。写入上下文设置 `guard=RequireAtomic` 时，必须同时覆盖逻辑提交与条件检查。仅对物理内容做条件更新仍不够。默认 `guard=PreserveBranches` 保留并发分支。

### 3.3 同一个版本模型怎样处理普通文件

**例子**　A 保存 `预算.pdf` 得到 `F / v1`，B 从该版本编辑得到 `v2`，A 又保存 `v3`。用户在历史里打开 `v1` 只读预览，另存会生成新对象。选择恢复后提交 `v4`，它的父版本是 `v3`，内容来自 `v1`。另一台机器随后能读到 `v4`，也能继续读 `v2` 和 `v3`。图中 v1 至 v4 是便于阅读的示例，实际 ID 不依赖时间或全局自增计数器。

```text
f  = files.saveAs("报表/预算.pdf", stream1, op1)
v2 = versions.save(f.objectId, stream2, [f.versionId], op2)
v3 = versions.save(f.objectId, stream3, [v2.versionId], op3)
old = versions.read(f.objectId, At(f.versionId))
v4 = versions.restore(f.objectId, f.versionId, [v3.versionId], op4)
```

| 操作 | 可依赖的行为 |
|---|---|
| 新建、打开、保存 | 文本先沿用现有编码和 BOM 处理，二进制直接传流。保存记录编辑开始时看到的版本。`Current` 只读唯一的当前版本，有多个分支时要求选定版本。新设备从远端重建目录，不需要原机器的数据库 |
| 版本列表与取回 | 列表含版本、父版本、操作、保存时间、来源设备别名、大小、当前标记与可取回状态。翻页绑定一个已验证视图，变更后刷新，游标失效可重扫。先按父子关系展示，再用稳定 ID 排序。历史内容缺失要标明，不得返回当前字节冒充旧版 |
| 改名、移动与另存 | 目录由逻辑路径前缀推导，首期无空目录和跨对象原子移动。单文件改名或移动写元数据版本，复用内容。另存生成新 ID，保留原件。跨空间复制按目标策略重新写入并回读，绝不自动删源。禁止通过另存把 MFA 或 Notes 内部对象转成明文 |
| 并发与解决 | 若已看见新版本，旧表单保存返回 `STALE_BASE` 并保留草稿。若两端都从 v2 同时提交，两个父级均为 v2 的分支都保留。可读指定分支、另存一份或合并。解决操作引用当前全部分支，候选改变要重审。禁止按设备时间、文件名或列表末项取胜 |
| 删除与恢复 | 删除追加墓碑，普通列表隐藏已删除对象。并发编辑与删除保留双方，显示待处理。恢复指定内容作为新版本，沿用当前名称，删除后恢复需再次检查路径占用。恢复后仍能查看删除记录。取消、权限不足、旧版不可读均不得覆盖当前版本 |

路径按 UTF-8、NFC、根内相对段处理，拒绝绝对路径、空段、`.`、`..`、控制字符及混淆分隔符。大小写差异和落到本机时的保留名、非法字符、同名占用须显式处理。路径查到多个对象时返回所有候选并要求改名或选择，避免无条件覆盖。任何从远端取回的名字都不授予本机文件写权限。

### 3.4 版本怎样落到任意后端

**由 Taomni 维护逻辑版本关系。** 每次修改只有一条可发布的提交记录。内容位置可指向不可变字节、分块清单或经过验证的原生版本。使用原生版本时无需再上传一份相同的历史内容。接入时最先验证完全依靠基本读写也能工作的方式。

```text
Version {
  schema, spaceId, namespaceId, objectId, versionId, operationId,
  parents[], action, restoredFrom?, writerId, displayTime,
  logicalPath?, metadata, byteLength, contentDigest, contentRef?
}
contentRef = Immutable(key, hash) | Chunks(manifestKey, hash)
           | Native(providerRef, nativeVersion, hash)

taomni-storage-v1/<spaceId>/
  descriptor-<digest>                           空间身份、格式与固定保护策略
  ns/<namespaceId>/
    revisions/<shard>/<objectId>/<versionId>-<digest>.rev
    payloads/<objectId>/<contentId>/<part>     加密分块或不可变对象
    originals/<objectId>/<contentId>/<name>    仅原件空间，完整可下载文件
    indexes/<snapshotId>-<digest>               可选，可从提交记录重建
```

1. **准备**　持久化操作 ID、对象 ID、版本 ID、父版本、来源快照、策略和预期摘要。重试沿用同一操作和字节。同一 ID 对应不同请求应拒绝。进程崩溃后可从受保护的暂存和回执恢复。源文件变化、尚未冻结完整输入或本地空间不足时暂停，不能上传混合内容。
2. **先存内容**　大文件使用有界缓冲、背压和流式校验。加密空间可独立认证每块，按需读取完整块再裁剪。原件空间每次内容保存生成一个可直接下载的完整文件，超出单次上传限制时使用后端的合并式分片，不能将散落的块当作原件。超出硬限制在提交前报错。原生模式的适用条件见 §7.2。
3. **最后提交**　内容写完并核对后才追加不可变 `.rev`。更新与删除永不覆盖旧清单。新清单读回、摘要与引用验证完成后签发回执。若远端只写入内容或原生版本，尚未发布清单，其他客户端仍按之前的提交读取。原件模式在这一阶段可能已能从云盘看到暂存的完整原件，需向用户说明。
4. **幂等与中断**　请求已发出但结果未知，先按操作 ID、键和摘要核对，再决定是否续传。相同操作同内容只认一次，异内容隔离。原生覆盖无法查明结果时禁止再次覆盖，显示待核对。取消中止网络，不撤销已落地的修改。断点按已确认块恢复，无固定修订或 Range 无效则重新下载。未提交的分块由任务账本追踪。
5. **可见与收敛**　文件索引按对象汇总所有有效版本，未被其他有效版本引用为父级的版本组成当前集合。无全局可改写的 `latest` 文件。发现父级、内容缺失或无效时保留最后已验证视图并标记不完整，阻止基于残缺视图的写入。定期按分片全量对账，索引只加速发现。客户端时钟和云盘列表顺序不参与选版。
6. **保留与迁移**　建议首期不自动清理已发布历史，空间紧张时显示版本用量、暂停写入并允许导出。逻辑删除不等于清除所有云端副本。后续按明确保留策略清理时，先检查当前分支、所有被保留版本、未决操作、恢复来源及离线副本。迁移需冻结发布、逐版读取校验、按目标策略重存内容并重写定位信息，保留对象 ID、版本 ID、父关系、删除和冲突。整体验证后才切换，缺一版就报告并保留原绑定。不得把只迁当前文件显示成完整迁移。

**跨业务的边界**　版本服务按对象承诺历史取回，无关业务表结构。同步日志记录各字段因果关系，且日志本身只追加一次。检查点用于加入与重建。后续若提供“恢复某篇便签”，应从受保留的历史重建该条，重新提交一次编辑。任何文件版本操作都不能回退整个同步游标、恢复已撤销的 TOTP 种子、改变 HOTP 计数或回滚 Vault。

### 3.5 数据集同步是存储服务的一个调用者

`src-tauri/src/sync/` 管理副本、绑定、轮询与密文传送。`src-tauri/crates/taomni-sync-protocol/` 只放版本化类型、批次编码、因果关系、封装和输入上限。`src-tauri/src/notes/sync/` 与 `src-tauri/plugins/mfa/src/sync/` 分别拥有业务事务、校验、冲突与通知。模块不依赖核心或其他模块。核心与插件间使用有界 RPC。新增数据集必须显式声明所有者、版本、权限、同步范围、删除语义、迁移和验证用例。

一个 `Binding` 将本机 profile、数据集种类、远端 `datasetId`、位置和密钥代次绑定。`datasetId` 同时用作该数据集的 `namespaceId`。一个数据集同一时间只向一个位置发布。`replicaId` 在本机加入时随机生成。连接 ID、备份设备 ID、飞书 `open_id` 和本机路径都不充当跨机身份。

```text
DatasetAdapter
  describe()                           -> owner, schema, supportedVersions, availability
  previewJoin(binding, remoteView)     -> planId, localRevision, frontier, counts, warnings
  commitJoin(planId, expectedRevision) -> bindingGeneration
  prepareBatch(maxBytes)               -> PendingBatch?
  applyBatch(verifiedBytes, guard)      -> Applied | Duplicate | Waiting | Conflicted
  acknowledge(batchId, hash, guard)    -> Ack
  resolve(conflictId, heads, choice)    -> ChangeId
  checkpoint(frontier)                 -> SealedSnapshot
```

`Applied`、已持久化全部候选的 `Conflicted` 和相同摘要的 `Duplicate` 才能推进连续进度。`Waiting` 保留密文，等依赖到齐。格式不兼容、身份错配、同标识异内容或认证失败时隔离对应数据集，不能跳过后报成功。

### 3.6 同步数据与本机持久化

数据集在同一套存储根中使用独立受限前缀。以下路径段均由协议生成，名称、正文和账户记录放在密文内。通用文件列表永远不能列举这些对象。

```text
taomni-storage-v1/<spaceId>/ns/<datasetId>/
  init-<digest>                              加密的初始描述和密钥封装
  writers/<replicaId>/<shard>/
    <batchNo>-<batchId>-<digest>.seg          自包含的加密批次或引用分块的加密清单
  chunks/<digest>                            密文分块
  snapshots/<snapshotId>-<digest>.snap       带进度向量的加密检查点
```

首个设备生成新 ID 并发布初始描述。加入时需要选择现有空间且校验配对材料绑定的 ID 和描述摘要。两个设备同时创建会得到不同空间，不能按重名自动合并。任何已有绑定遇到根目录失踪、权限收回或空列表，都先停止发布并核对，绝不自动创建同名空库。

| 持久化位置 | 内容与约束 |
|---|---|
| `<profile>/storage-control/` | 命名空间授权、文件版本索引、任务账本、未确认回执、受保护的离线内容和暂存分块。排除出整包恢复。已确认的索引可重建。未发布的本机保存是用户数据，不能按缓存清理 |
| 每个数据所有者自己的 SQLite | 在启用时增加 `sync_meta`、`sync_outbox`、`sync_seen`、`sync_heads`、`sync_conflicts`、`sync_aliases`。保存绑定代次、下一个序号、待发操作、已应用批次摘要、字段版本、删除标记、待解决分支及本地 ID 映射。同步表有独立版本，不持有连接凭据或可直接解密远端的密钥 |
| `<profile>/sync-control/` | 同步引擎保存位置引用、运行代次、同步计划、已知远端进度下界与进程锁。传输任务复用 storage-control。独立于可恢复的业务库，明确排除出备份。缓存可丢弃，不能单凭缓存推进业务进度 |
| 系统凭据库 | 按本机 profile、连接及用途分区。保留已有飞书凭据地址和刷新锁。同步密钥使用独立服务名与数据集范围。任何可恢复归档都不能自行恢复发布权限 |

`sync_outbox` 存下写入当时的变更和父版本，避免异步任务稍后读到另一版数据。Notes 可在系统凭据暂不可用时继续本地保存，待发内容的本地保护级别沿用 `notes.db`，发出前完成加密。MFA 待发记录与冲突候选含种子时必须始终在宿主内用本机密钥保护，磁盘和临时文件不能出现明文种子。已发布且无需参与合并的本地历史尽快清理。备份快照应从副本中剔除可重建的传输状态和待发历史，保留业务记录和需要用户恢复的冲突候选。不得改写运行库或丢弃尚未解决的用户内容。

## 4. 数据集怎样进行多端同步

### 4.1 版本与事务

- 每个数据集独立维护写入序列。一次业务事务产生一个 `changeId = (replicaId, seq)` 和一组操作。`seq` 从 1 连续递增，同事务分配并持久化。每项操作包含 `entityType, entityId, action, changedGroups, parents, values, schemaVersion`。同一事务内同一字段组合并成最后的值。删除用明确的 `tombstone`，不依赖文件或行是否存在。
- `parents` 记录编辑时实际观察到的字段组版本，删除还要记录整个实体已见的版本。每个批次再带写入者 ID、连续序号范围、批次序号、前一批摘要和依赖进度。`frontier` 是每个写入者已经连续应用到的最大序号。设备时间只用于展示、到期提醒与 TOTP 计算，不决定谁覆盖谁。
- SQLite 业务写入、字段版本变更和写出队列必须同事务提交。操作失败整笔回滚，避免业务已保存但没有同步记录。遇到磁盘满要明确报告保存失败。远端应用、冲突候选、去重记录和进度更新也在同一个业务库事务中完成，使用 `origin=remote` 抑制回传。用户主动解决冲突是新的本地写入。
- 一个 profile 在一个数据集上只有一个传输任务，用本机 OS 文件锁协调多个进程。业务库依然可并发提交本地修改。远端无全局互斥要求。网络上传和等待重试期间不持有 SQLite 事务、Vault 操作租约、插件 actor 或备份冻结锁。

### 4.2 一轮同步

1. **检查**　取得任务所有权，冻结本轮 `bindingGeneration`、profile 代次和连接身份。检查代理、授权、空间身份与数据集可用性。MFA 额外检查插件实例、操作授权和 Vault 安全代次。任何代次变化都阻止迟到结果提交。
2. **拉取**　发现各写入者，从最后连续位置开始枚举。按依赖顺序验证摘要、密文认证、版本、大小和序号。乱序批次进入等候队列，缺口不能用“见过的最大值”跳过。接收新变更时，本机尚未上传的版本同样参加比较。跨写入者依赖缺失时先补拉，持久缺口显示修复提示。
3. **应用**　所有者在事务内合并，提交后通知窗口。崩溃后重复下载相同批次可直接确认。相同 `(replicaId, seq)` 或 `batchNo` 对应不同内容时停止该流，检查是否复制了本机 profile，禁止选择时间较晚的文件。
4. **上传**　按序把待发记录封装成批次。第一次发送前持久化 `batchId`、序号范围、对象键、摘要和确切密文字节，重试使用相同字节。普通小批次一次上传。大批次先写分块、逐块核对，再发布包含全部分块摘要的加密清单。没有清单的分块不可见为业务变更。
5. **确认**　读回验证后，数据所有者只确认本批范围，新提交的记录继续排队。超时、断网或取消发生在发出请求后时，先按原键核对。相同摘要视为同一次提交，同名异内容隔离。对明确未写入的请求可重发。若列表存在延迟，先退避重查，即使产生同内容副本也只应用一次。
6. **复查**　再拉一次最新进度并上报本轮结果。已上传不等于全部设备已经收到。冲突记录持久化后可继续同步其他条目。暂停与取消只停止后续工作，已经确认的远端操作不会因本机取消而撤回。

**顺序示例**　设备 A、B 都从正文版本 `A:7` 编辑。A 提交 `A:8`，B 提交 `B:3`，两个修改的父版本均为 `A:7`。无论先收到哪一个，最终未决集合都是 `{A:8, B:3}`。用户合并后提交 `A:9`，同时引用两个父版本。若 B 还在离线编辑 `B:4`，它没有见过 `A:9`，重连后仍需保留该分支。若 B 只改置顶，两个修改分属不同字段，直接合并。

### 4.3 查询成本、离线与回收

首轮参数建议在本地保存后 3 秒合批，连续编辑最迟 30 秒触发一轮，启动、恢复联网、回到前台和手动同步时优先拉取。前台空闲约 60 秒轮询，后台退到 5 分钟并加抖动。收到限流按 `Retry-After` 与指数退避执行。参数是实测前的起点，需用两端可见延迟、空闲请求数、每千条变更对象数及首次加入耗时校准，不能承诺秒级实时。

- 数据集建议以 1 MiB 密文为单个同步段的目标上限，超出走分块。普通文件另按后端能力处理。MFA 宿主已有 [4 MiB 帧上限](../src-tauri/crates/taomni-plugin-sdk/src/sensitive.rs)，需计入编码和 RPC 开销，按页取批，不扩大帧限制。单条超限保留本地并提示，禁止截断正文或留下半个账户。
- 写入者按固定数量批次分目录，例如每 256 批一段。常规扫描只列写入者和未封满的尾段，定期及手动执行全量元数据对账。分页令牌只用于一次扫描。游标失效、目录重建或中途失败时从已验证进度重扫。已验证的完整段无需反复下载。
- 加密检查点保存当前业务状态、字段版本、各流连续进度与链尾、未决分支、ID 映射和删除标记。新设备验证快照后补齐后续和其他分支，多个快照互不包含时选一个有效基线并补拉差额。首次发布完整基线时最后写清单，其他设备不得加入半成品。
- 首期保留远端日志和删除标记，提供容量提示，避免误删离线设备还需要的历史。检查点只优化读取。接近云端配额时暂缓上传，允许换空间。后续物理回收需要可验证快照、在用写入者全部确认和明确的退役流程。不能仅以“超过若干天”清除删除标记。超过保留边界的旧副本必须重新加入。

## 5. 两个数据集的具体行为

### 5.1 Notes

在 [DB 层](../src-tauri/src/notes/db.rs) 提取接受事务的内部写函数，覆盖创建、全文更新、条件保存、元数据、完成、归档、标签、步骤、删除和 AI 撤销。已有 `update_metadata` 自开事务，改由最外层持有，内部复用同一事务或保存点。不能把新逻辑只接在前端 `publishNotesChange` 上。

| 字段组 | 同步和合并规则 |
|---|---|
| `title`、`body` | 分别记录版本。没有共同修改的字段直接合并。同一字段并发且内容不同，保留两份，提供比较、选用一版、合并保存或另存为新便签。首版暂不自动逐行合并 |
| 完成、归档、颜色、置顶、优先级 | 每个字段独立。传输最终值，禁止重放“切换”操作。重复接收不改变结果。空值表示清除，字段缺省表示保持 |
| `due_at / reminder_at / repeat_rule` | 作为一个日程组，保留原时间语义。每台设备按本地时区重算筛选与提醒。只在日程、完成或归档变化时清旧提醒。已读确认留本机，所以同一提醒可能在多台设备各出现一次 |
| 步骤 | 保留步骤 UUID。沿用 [set_steps](../src-tauri/src/notes/db/steps.rs) 的有序整组语义，同组并发修改保留两份列表。不得把内部的先删再插翻译成一连串业务删除 |
| 标签与关联 | 标签按 UUID 管理。现有 [标签表](../src-tauri/src/notes/db/tags.rs) 名称唯一，沿用 trim 后的 SQLite 比较规则。同名不同 ID 用确定性最小 UUID 作为同步代表，别名映射保留本机 ID 和关联。颜色或重命名冲突交给用户。关联按单个 `(noteId, tagId)` 合并，先应用标签再应用引用 |
| 来源与附件 | `source_tab_id / source_session_id / source_uri / source_title` 默认留本机。Markdown 中已写入的链接按正文加密传输，不自动上传引用文件或访问远端给出的本地路径 |

将各字段保留为一组未被后继写入取代的版本。收到新版本，移除它明确引用的父版本，保留没有因果先后的分支。相同值可折叠展示但要保留全部父引用。分歧时按稳定 ID 排列，主视图明确标注待处理，任何未选择的内容都可恢复。解决操作带当前全部候选 ID，候选变化则要求重读。任务更新、旧版全文更新与步骤替换补充期望版本检查，阻止已打开的旧表单把刚同步的结果当作新基线覆盖。

**删除和编辑相遇**　记录涵盖已见实体版本的删除操作，再由原逻辑物理删除本地业务行。保留可还原并发修改所需的加密历史或完整分支快照。若删除已覆盖所有编辑，远端副本消失。若与未见编辑并发，普通列表保持删除状态，冲突区保留编辑版本，允许确认删除或另存新 UUID。归档始终可逆。删除标记对迟到的旧更新继续生效。

**窗口联动**　应用成功后发送 `taomni://notes-changed {noteId, token}`，批量场景增加按 ID 集合合并的刷新入口。让 [notesContentStore](../src/stores/notesContentStore.ts) 的干净文档重读，脏草稿保留原文并标记 `conflict/missing`。保留本机 `expectedTitle/expectedBody` 条件保存，远端内容不得触发自动保存草稿。同步刷新目录、任务、标签、提醒与 Workspace，过期请求不能改写当前选中的记录。

### 5.2 MFA

**安全边界**　签名 MFA 宿主继续独占业务库，并在 [Store::admitted](../src-tauri/plugins/mfa/src/store.rs) 的外层事务内写业务数据和待发记录。宿主自行拆封本机种子、生成同步密文，再把密文交给核心传输。目标宿主认证并解密后，使用目标机自己的固定密钥、随机 nonce 和目标本地账户 ID 重新加密入库。两台电脑可以有不同的主密码。同步路径不使用 `mfa_export_uri`、剪贴板、二维码或还原 Vault。

1. **开通与授权**　单独显示将同步的 TOTP 数量和排除的 HOTP 数量。开通、加入、重新配对和轮换要先验证本机主密码，建立限本机与指定空间的长期同意记录。每次宿主操作仍要求 Vault 已解锁、经过本轮准入并取得短时授权。取消授权或重置后失效。现有逐账户明文导出仍要单独验证，不能沿用同步授权。
2. **种子与身份**　同步记录含稳定 `entityId`、TOTP 种子、算法、位数、周期及元数据。目标宿主通过 [本机去重逻辑](../src-tauri/crates/taomni-mfa-engine/src/crypto.rs) 重新计算指纹，保留已有本机账户 ID 并建立映射。禁止把本机密文、nonce、指纹或 `key_check` 当成跨机标识。相同 TOTP 配置和种子、不同 ID 要合并身份并保留元数据分歧。仅发行方和账户名相同不能认定重复。
3. **修改与删除**　发行方、名称、分组、备注、置顶分字段合并。种子及算法参数作为不可变整体。同一 ID 遇到不同种子则隔离并要求重验，禁止静默替换。同名不同种子提示区分账户。正常换种子以新账户加明确删除旧账户完成。单条删除提示影响其他设备，删除与编辑并发时保留受保护候选，待确认前不显示争议账户的验证码。所有冲突界面只显示脱敏元数据，不展示种子。
4. **HOTP 隔离**　初始导入、队列、快照、恢复、合并和删除均以 `kind == totp` 为白名单。收到 HOTP 类型或试图映射到本地 HOTP 的操作一律拒绝。`mfa_hotp_next`、`mfa_mark_used`、生成当前/下一验证码、排序与偏好不发事件。两台离线设备无法安全分配同一计数器，取最大值也无法消除已经发生的重复出码。
5. **插件生命周期**　拟增 `sync.mfa` 权限与 `sync/preview`、`sync/prepare`、`sync/apply`、`sync/ack` 等仅核心可调的宿主命令，配套专用 `OperationKind` 和 SDK 授权。校验签名、owner、实例、代次、目标数据集和方向。由 [核心调度](../src-tauri/src/plugin/dispatch.rs) 分配操作上下文，通用 [plugin_invoke](../src-tauri/src/commands/plugin.rs) 拒绝 `sync/`。不向插件提供云登录凭据或网络权限。
6. **锁定与停用**　Vault 锁定、切换主密码、禁用、卸载、冻结快照、迁移或重置时撤销在途许可，清理临时明文，丢弃迟到结果。快照释放后自动重试，停用不传播删除。重置本机库、永久删除本机插件数据都解除本机绑定，绝不转换成远端批量删除。无插件、旧插件、旧库未迁移或缺密钥时可继续同步 Notes。远端已收到但本机未确认的批次在重新准入后对账。
7. **刷新**　事务成功后只发 `taomni://mfa-changed {revision}`。主窗与悬浮窗沿用 [mfaStore](../src/stores/mfaStore.ts) 的 Vault 与插件代次检查，清理无效账户和旧码，解锁时重读。离线出码依赖本机时间，时间偏差应提示校时，不能通过同步验证码修正。

## 6. 加密与设备信任

### 6.1 普通文件按空间选择保护方式

**已确认**　新建普通文件空间默认 A，可以显式选择 B。一个空间只允许一种保护方式，其他设备加入时读取并核对同一描述。切换方式需迁移到新空间，不能悄悄改变旧版本的可见性。普通文件空间与同步空间可共用一个飞书连接和父目录，具有不同的空间 ID 和密钥。

| 模式 | 云端可见内容 | 使用与风险 |
|---|---|---|
| A 加密保存（默认） | 随机标识、密文、长度与时间。文件名、原文摘要、逻辑路径、来源设备及版本说明均加密 | 采用独立于 Notes 和 MFA 的空间密钥与恢复材料。先解锁才可读取。分块绑定空间、对象、内容 ID 和块序号，清单认证全部引用。改名或恢复可复用同空间已验证内容。采用原生版本的加密文件以一个带分块认证的密文容器上传，清单只引用已固定的原生版本 |
| B 保留原件 | 有权限者可看到原文件名和内容，直接下载各次保存的原件。逻辑目录及历史解释由 Taomni 管理 | 创建前明确提示云盘共享范围和历次内容都会可见。单独认证版本清单，摘要绑定原始字节。加入 Taomni 管理历史需配对，直接下载原件不需要 Taomni。B 的原件或名称不符合后端限制时说明原因，不自行转为密文或拆散 |

每个文件空间生成独立随机密钥，沿用 §6.2 的恢复码和系统凭据库机制，按命名空间和用途派生密钥。A、B 都加密并认证版本清单，B 仅将文件内容及原件名公开给有云盘访问权的人。云端清单只能包含可跨客户端解析的对象标识，禁止放入本机连接引用、临时下载链接或令牌。加入新机时从配对材料核对描述摘要，防止把 A 错认成 B。

两个模式都只接受通过 Taomni 提交的版本。外部改名、覆盖、移动或删除原件会触发定位与摘要核对。受影响版本标明不可用或需重新导入，禁止悄悄当成合法更新。B 迁入 A 不能让旧目录或已经分享的原件失效。A 迁入 B 需明确确认明文导出范围。**Notes、MFA 和插件内部同步数据永远不能选择 B。**

### 6.2 数据集与密钥


- 每个数据集生成独立随机 256 位数据密钥和独立高熵恢复码。恢复码使用带校验的可抄录编码，携带空间、数据集、版本和描述摘要等定位信息。恢复码中的随机秘密经标准 HKDF 派生包装密钥，只将包装后的数据密钥随初始描述上传。使用成熟库的 AES-256-GCM、系统安全随机数和独立用途标签。不同对象和用途派生不同子密钥，每次新加密使用新 nonce，失败重发原密文。
- 封装格式含格式版本、空间、数据集、密钥代次、对象 ID、对象类别、nonce、密文和认证标签。固定编码的头部作为认证附加数据，分块还绑定批次和序号。业务对象、备注、标题、记录 ID、操作和设备名称均在密文内。SHA-256 检验传输字节，身份和内容认证依靠密钥与认证标签。版本不认识、长度越界、引用越界或认证失败时拒绝应用。
- **分别保管**　Notes 数据密钥存系统凭据库，系统凭据库锁定时只暂停同步。MFA 数据密钥在宿主内用本机固定密钥派生的专用包装密钥再封装，外层密文由本机凭据库保存。按操作解封、使用后清零。这样即使 Notes 已配对，也没有权限解开 MFA。更改本机主密码后重新核验绑定，本机固定项失效时必须重新配对。
- **新设备**　先在该设备独立获得目标目录访问权，再通过可信的线下渠道输入对应恢复码。首次显示和输入只在专用敏感对话框中短时处理，禁止进状态持久化、日志、遥测、URL、云目录、自动剪贴板和备份。没有恢复码也没有可解锁的原设备时，云账号无法解密数据。原设备还在时可重建新空间和恢复码。应另存飞书登录恢复手段，避免飞书登录所需的唯一 TOTP 恰在未解锁空间中。
- **信任限制**　持有数据集密钥且能写目录的设备受信任。共享密钥能认证数据集，无法证明某个自然人的身份。远端仍能观察对象数量、大小、时间和访问模式。已加入设备通过本机进度下界和批次链检测回退或缺失，全新设备无法单独证明云端从未隐藏最新批次。关键恢复应与仍在线的可信设备核对进度。
- **设备遗失**　撤销其云访问权，使用可信副本建立新密钥代次和新位置，重新配对保留的设备。旧设备写入的旧代次数据不进入新空间。无法抹去已下载的副本，也无法让旧 TOTP 种子失效。若种子可能泄露，需要在对应服务重新绑定验证器。初版不声称能在共享云账号下单方面远程擦除或立即撤权。

## 7. 飞书优先，其他后端如何接入

### 7.1 从现有飞书备份提取共用能力

1. **连接管理**　先让现有备份继续通过兼容外观调用。抽出与 `BackupTarget` 解耦的 `ConnectionService`，输入为 `connectionId + purpose + networkPolicy`，授权会话另带 `ownerId, revision`。保留 [原有控制目录](../src-tauri/src/backup/control.rs) 和系统凭据索引作为首期唯一连接数据源，不复制 refresh token。把 [授权任务](../src-tauri/src/backup/feishu/auth_service.rs) 对备份计划和任务表的依赖放回备份外观，允许只配文件或同步而不新建备份计划。
2. **授权与账号切换**　同一 profile、同一连接的刷新只执行一次，保留跨进程文件锁和 `refresh_in_flight` 的不确定结果保护。其他消费者等待并重读。显示哪些文件空间、备份计划和同步绑定在用，移除最后引用前才能清理凭据。重授权发现账号或租户改变，停写并重新选根、校验空间。不同应用的 `open_id` 不用于跨设备身份判定。每台设备独立授权，不复制 CLI 或另一台设备的用户令牌。
3. **Drive 客户端**　抽出分页、定位目录、上传字节、按 token 下载、请求限速和取消。备份保留版本探测、分片归档、历史恢复和当前文件名。同步仅创建不可变对象，按父目录 token 与对象摘要核验，不要求飞书提供条件更新、唯一文件名、目录锁或增量推送。相同名称可能对应多个 token，逐候选核对，根或目录有歧义时停写并引导选择。
4. **权限**　以现有 `offline_access`、`drive:file:upload`、`drive:file:download`、`drive:drive.metadata:readonly`、`space:folder:create`、`space:document:retrieve` 为候选集合，逐接口核对用户态所需最小权限。仅存储文件与同步不申请聊天、在线文档编辑和删除权限。共用连接缺权限时明确重新授权，不能让重授权缩减备份仍需的权限。
5. **先做兼容性验证**　用两个独立 profile 和测试云目录验证同一用户不同应用能否读写同一目录、授权续期互不挤掉、分页完整性、同名文件、上传后可见延迟、大小与频率限制。连接测试先读，用户选择写入测试时只上传合成密文，不能改动或探测唯一备份。没有清理权限时提示测试对象保留。实测不满足读写或可发现性即阻止启用并显示原因，不能降级为覆盖单一文件。

### 7.2 飞书可复用到哪一级

| 证据 | 可以得出的结论 | 尚不能据此承诺的能力 |
|---|---|---|
| [现有 FeishuProvider](../src-tauri/src/backup/feishu/mod.rs) 的 `small_upload / probe / capabilities` | 小文件覆盖会传既有 token，并检查返回 token 一致且有 `version`。分片完成校验 token，现有 `Receipt.version` 置空。能力表已有 `native_version_upload` 和 `current_download` | 暂无向通用调用方提供的普通文件历史枚举、指定版本取回与条件提交契约 |
| [仓库原生验证记录](unified-backup/implementation-status.md) 与[早期 API 调研](unified-backup/feishu-auth-alternatives.md) | 已有个人账号 Windows 记录证明同 token 备份上传、当前版本下载、网页手动回退后再下载，以及约 25.2 MB 分片上传。旧调研当时未发现下载版本参数 | 网页手动回退会改变当前文件，不能拿它充当只读历史。早期第二设备验证未完成 |
| [飞书官方 Node SDK 1.79.0](https://www.npmjs.com/package/@larksuiteoapi/node-sdk/v/1.79.0) 的 [Drive 类型声明](https://unpkg.com/@larksuiteoapi/node-sdk@1.79.0/types/index.d.ts) | 本次核对发布包中的 `drive.file.download.params.version?`、`uploadAll` 和 `uploadFinish` 的可选 `version` 返回值。`drive.fileVersion.list` 的 `obj_type` 仅有 `docx / sheet`，指在线文档或表格 | SDK 字段是验证线索。仍须确认返回的版本能否直接用于同一普通文件下载、多久可用、授权范围及多端行为。不能拿在线文档的列表接口列 PDF、ZIP 或加密文件 |

本次已核对公开发布包，未连接用户云盘。网络环境无法直接读取飞书[普通文件下载](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/reference/drive-v1/file/download)和[文档版本列表](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/reference/drive-v1/file-version/list)页面。实施前复核公开参数与最小权限，在隔离目录验证。禁止调用网页私有接口、猜测版本序号或自动回退当前文件做探测。

**统一的版本接口，按能力选择内容存储方式**

| 适用条件 | 内容怎样保存 | 历史与恢复怎样工作 |
|---|---|---|
| 基本读写可靠，原生历史不完整或未知。首个可交付路径 | `Managed`。每次内容写入独立不可变对象，最后写版本记录。A 存密文，B 存完整原件 | Taomni 从版本记录列出、读回和恢复。消耗额外文件数和存储量，完全不依赖原生版本 |
| 能稳定写出、读取特定原生版本，缺少普通文件版本列表 | `NativeContent`。内容交给同一后端文件的原生版本，记录 `providerRef + nativeVersion + hash`。版本目录继续由 Taomni 保存在云端 | 新机从远端记录重建列表。直接按原生版本取字节，校验后恢复。无须复制第二份内容或依赖首台电脑的缓存 |
| 还具备等价的原生版本列表、恢复或条件写 | 在 `NativeContent` 上逐项启用 `listRevisions / restoreAsNew / conditionalWrite` | 原生列表用于加速或核对，按已认证提交映射逻辑 ID。原生恢复必须生成新版本、保留旧版且返回可核对回执。否则读取旧版再提交新版本。提供方自行产生的额外版本不自动纳入可信历史 |

**启用条件**　针对账号、应用、文件种类、大小和上传路径分别验证。初次写入和覆盖都必须拿到可重读的稳定引用。重复请求、并发写入和响应丢失时能用操作身份判定是否成功，读取旧版不会改变当前版，后端保留承诺覆盖空间约定。B 还要求云盘权限持有人能直接取得各版原件。若服务会按天数、数量或配额自动淘汰旧版，无法满足首期保留约定，则继续使用 `Managed`。通过测试之前默认关闭原生历史。

**一致性约束**　策略随对象的首个提交固定。原生文件的“当前内容”不能代替 Taomni 已提交版本。两端同时覆盖同一 token 时，两条回执必须各自指向准确且独立可读的历史内容，否则不启用。原生能力丢失、版本缺失、超过已验证的大小或准备更换后端时，保住已知历史和未提交本地内容，停止受影响的写入。只有在完整导出并验证全部引用后才能显式迁移。防止同一对象出现两套互不可见的历史。

### 7.3 后端映射与可选能力

| 后端 | 必需对象读写怎样落地 | 版本能力与验证重点 |
|---|---|---|
| 飞书云盘（首期） | 目录 token、文件 token 与逻辑键映射，按页列举。复用 [Drive 传输](../src-tauri/src/backup/feishu/mod.rs)、[请求重试](../src-tauri/src/backup/feishu/request.rs) 和 [代理](../src-tauri/src/backup/network.rs) | 按 §7.2 验证，分别记录小文件、分片与跨机结果。同步批次始终使用不可变追加 |
| OneDrive | Microsoft Graph 的 drive / item 标识，用户指定目录，独立桌面 OAuth | 验证 DriveItem 版本读取、保留、ETag、上传会话和 delta。禁用自动覆盖与改名，游标失效重扫 |
| Google Drive | 文件 ID、父文件夹 ID 和应用属性绑定逻辑键，独立 OAuth | 核验二进制 revisions 的保留与下载条件，区分在线文档。测试同名、应用可见性、Changes 游标与失效重扫 |
| MySQL 等 DBMS | 专用 schema，固定 SQL、参数化查询、事务提交。复用 [SQLx 连接](../src-tauri/src/database/sql/connection.rs)，独立连接池，校验证书和主机名 | 以唯一键提供幂等追加，事务可优化提交。通用版本表述不变。避免复用查询工作台的活动事务、历史与 schema |
| SFTP Server | 限根目录，随机临时名，核验后同目录发布。提取 [SFTP 建连](../src-tauri/src/filebrowser/sftp/connection.rs)，校验主机密钥，拒绝链接越界 | 默认 `Managed`。验证独占创建与 rename 语义。读者忽略 `.part`，无可靠原子替换时仅承认完整且匹配摘要的提交 |
| OSS / S3 兼容存储 | bucket + prefix + 对象键，先内容后清单。复用 [对象存储](../src-tauri/src/objectstorage/mod.rs) 的兼容端点与流式传输 | 按桶检测版本开关、VersionId、特定版本下载、生命周期、删除标记与条件写。分片 ETag 不能代替字节摘要 |

建议 DBMS 存 `storage_objects(space_id, namespace_id, object_key, upload_id, digest, byte_length, created_at)` 和 `storage_parts(space_id, namespace_id, upload_id, part_no, payload)`。前者前三列为主键，后者前四列为主键。每次独立上传分配不同的 `upload_id`，避免并发分块混写，键按字节区分。单块使用有界 BLOB，分批写入，校验完整后才插入可列举的对象行。唯一键冲突后核对摘要再确认。应用按最小权限执行 `SELECT / INSERT`，建表由独立初始化身份完成。分页按键遍历并重扫活跃区，不把乱序提交的自增 ID 当成无缺口进度。DBMS 无需维护任何业务表。

**所有连接共用的运行规则**　默认跟随设置代理，允许按用途单独保存代理或显式直连。直连绕过环境和系统代理。代理不可用或协议不支持所选线路时中止并说明，不回退直连。连接、传输、校验各阶段可见，显示已传字节、已知总量和百分比，未知总量显示不定进度。取消信号终止 I/O，重启后复用已校验分块。Range 必须验证偏移、总长及版本，不匹配则废弃部分文件并告知重下。错误信息只含脱敏原因、重试时间和可执行操作。

## 8. 设置、首次合并与恢复

[设置示意图 V1，可编辑 SVG](central-storage/settings-v1.svg) 展示约 568 CSS px 宽的设置区，含“便签有冲突、MFA 已同步”的状态。图中数量与时间均为示例。

![共用存储位置和按功能分别配置两种方案](central-storage/settings-v1.svg)

**设置图 V1 仍用于比较同步范围。** A 共用一个默认位置，少配一次。B 可以把两个数据集分别放在不同目录或账号下。此处按 A 草拟，尚未收到选择。普通文件通过独立的文件空间访问，可复用连接与位置，单独授权。

### 8.1 数据集同步路径

| 场景 | 操作与界面结果 |
|---|---|
| 未启用 | 在“设置 → 备份与恢复”下方新增同级可搜索分组“集中存储与同步”。默认全关，不扫描云盘，不改动现有备份。提供“创建同步空间”“加入已有空间”和“文件空间管理”。首期只显示可用后端 |
| 首台设备 | 选择飞书连接或新授权，选目录、测试连接、勾选数据集。显示 TOTP / 略过 HOTP 数量和 Notes 范围，逐数据集保存恢复码。确认后建立本机绑定、生成一致的初始基线，发布完成标记后才允许其他设备加入 |
| 第二台设备 | 独立授权，选现有空间，输入所选数据集的恢复码。MFA 还需本机主密码。只读预览“本机新增、远端新增、已匹配、冲突、仅本机保留”数量。默认合并保留双方。相同 ID 但内容不同且缺共同基线时进入冲突。不同 ID 的同标题便签不能直接去重。空本机只拉取，空列表不能推导删除 |
| 确认与中断 | 预览绑定本机修订和远端进度，确认前改变则刷新差异。预览取消不改业务数据。确认后按数据集记入可恢复任务，使用事务和分批进度。初始化期间新修改进入本机队列。中断后从最后已确认批次恢复，不声称能撤销已发布批次 |
| 日常运行 | 各数据集显示已同步、待上传、等待解锁、离线、需授权、冲突或失败，以及上次成功时间。可立即同步、查看进度、暂停、重试或比较版本。后台故障保留待发队列。仅当本机队列为空、无缺口且无冲突时显示已同步 |
| 暂停或退出 | 暂停可跨重启，继续记录本机变更。关闭开关表示解除本机绑定，先提示未上传数量、提供先同步或保留本地退出。保留业务数据和云端历史，撤销本机同步授权、清除对应密钥及无用缓存。不能将退出解释为删除所有数据。重新加入需预览 |
| 切换存储 | 先同步并暂停旧目标的各设备，核对已知进度、冲突和离线设备，再从可信副本为新位置建立加密基线，带上未决版本与删除标记。回读核验完成后切换本机绑定，其他机器逐台重新加入。旧位置保留为历史，切换失败仍可恢复原绑定。没有全局锁，离线旧机的额外修改必须单独合并，禁止同时向两处写 |

### 8.2 控制面与事件

Tauri 同步命令建议收口在 `src-tauri/src/commands/sync.rs`，同步注册到 `commands/mod.rs`。外部 DTO 使用 camelCase，内部计数器用 u64，跨 JS 的序号用十进制字符串。保留旧 Notes、MFA 和备份 IPC。示意签名如下。

```text
sync_status() -> { revision, locations, datasets, jobs }
storage_connect(purpose, connectionId?, proxy, requestId) -> authorizationSession
sync_preview(mode, locationId, datasetKinds, requestId) -> { planId, revision, counts, warnings }
sync_confirm(planId, expectedRevision) -> jobId
sync_run(bindingId) | sync_pause(bindingId, paused) | sync_cancel(jobId)
sync_conflicts(bindingId, page?) -> { items, nextPage? }
sync_resolve(bindingId, conflictId, expectedHeads, choice) -> revision
sync_disconnect(bindingId, expectedRevision, keepLocal) -> revision
```

授权、恢复码和主密码用专属短时会话输入，绑定真实窗口、用途、请求 ID 与有效期。普通状态和事件无敏感值。`taomni://sync-changed {bindingId, jobId, revision}` 只通知重新读取状态。控制字段含 `phase, pendingCount, conflictCount, receivedBytes, totalBytes?, lastSuccessAt?, nextRetryAt?, errorCode?`。按绑定及修订号丢弃旧结果，切换设置或关闭窗口要释放监听。授权 A 的取消和完成均不得覆盖正在看的 B。错误按 `AUTH_REQUIRED / VAULT_LOCKED / RATE_LIMITED / QUOTA / MISSING_RANGE / INTEGRITY / UNSUPPORTED_VERSION / STALE_PLAN` 等分类，分别给出重连、解锁、等待、换空间、补拉、检查空间、升级或重审入口。

**界面规范**　复用 [设置分组](../src/components/settings/panel/SettingsPanelView.tsx)、[搜索索引](../src/components/settings/settingsSearch.ts)、`src/components/ui/` 的 Button、SettingsSwitch、Modal 和窗口级 `appDialogs`。支持中英文、主题与字号两端、键盘操作、IME、焦点回到原触发器、危险操作默认取消。忙碌时防重复提交，保留取消入口，错误就近显示。遵守 [UI-STANDARD](ui-standard/UI-STANDARD.md) 的 UI-FND-03a/04、UI-BTN-03/04、UI-INP-06、UI-DLG-04/06/07、UI-FBK-04、UI-FRM-01/02/05/06、UI-PAT-07/08/09。无新增 §9 例外。

### 8.3 数据库升级、回滚与备份恢复

- **兼容旧库**　同步表作为可选扩展，事务创建，使用独立的 `sync_schema_version`。保留原业务表和 MFA 的 `PRAGMA user_version=1`、`dataSchemaVersion=1` 以及旧数据路径。当前 [迁移校验](../src-tauri/src/plugin/migration_commit.rs) 明确要求版本 1，[宿主](../src-tauri/plugins/mfa/src/store.rs) 拒绝未来版本。仅当新旧宿主实际读写、重启、迁移和回滚测试证明双向兼容时才沿用 v1。若需改变旧业务表语义，则同时升级清单、引擎、迁移和恢复契约并禁止不兼容回滚。
- **旧版写入**　新插件声明 `minCoreVersion` 和能力，兼容新增不改变 `coreApiVersion`。回滚到没有同步能力的版本时暂停对应任务，保留单机功能。重新升级、进程重启或发现非同步写入后，数据所有者以已记录的业务投影摘要按 ID 对账。意外缺行、重置或密钥异常进入预览，不能自动生成删除。摘要只覆盖同步字段，MFA 在宿主内做带密钥的本地比较。
- **备份期间**　遵守现有 [插件快照冻结](../src-tauri/plugins/mfa/src/snapshot.rs)、[离线数据集](../src-tauri/src/backup/plugins/offline.rs) 与 [Vault 配对](../src-tauri/src/backup/plugins/contracts.rs)。备份前后不要求用户解锁。统一处理在线、停用和卸载保留数据三种副本。备份收口只处理已暂存的 SQLite 快照，不访问运行中的插件明文数据。恢复后将未决冲突作为本机恢复资料，不能自动发送。
- **恢复期间**　接到还原意图时撤销同步任务，使用现有 [profile 排他恢复](../src-tauri/src/backup/coordination.rs)。重启后对受影响数据集进入“恢复后待核对”，即使本机仍有有效授权也不自动发布。旧归档里的绑定、待发序列、设备 ID 和游标失效。重新读取云端并展示差异，用户确认后分配新 `replicaId`，合并本地内容或将历史记录另存为新 ID。旧备份不能让已删除数据自动复活。
- **首次启用失败**　单个所有者内失败回滚，不要求 Notes 与 MFA 跨文件原子提交。若 Notes 成功、MFA 暂时不可用，分别报告，重试 MFA 不得重复导入 Notes。发现系统凭据不可用或没有恢复材料时保留本地功能，禁止明文降级。

### 8.4 普通文件的入口与状态

[普通文件示意图 V2，可编辑 SVG](central-storage/files-v2.svg) 左侧是“文件 → 另存到集中存储 → 新建文件空间”，右侧是“版本历史”。约 560 CSS px 宽，示例时间、版本序号和设备名仅作说明。A 与 B 都提供，创建时默认选 A。设置图 V1 的 A / B 仅指同步位置布局，与这里的保护方式独立。

![创建普通文件空间时选择保护方式，历史列表恢复为新版本](central-storage/files-v2.svg)

- **首个接入点**　建议先在支持另存的编辑器增加独立操作，复用 [现有另存入口](../src/lib/notepad/ipc.ts) 的交互习惯。先冻结文档内容和编码，选择文件空间和逻辑名称，显示保护方式及已存在的对象。原“保存”“另存为”和本地历史行为不变。首次操作保存云端副本，原本地文档路径和未落盘状态不被清除。通过集中存储打开的文档才把日常保存指向该对象。
- **多端**　另一电脑通过连接加入已有文件空间，核验描述和授权后拉取目录。按需下载，按已验证版本缓存，前台刷新、显式刷新及重连时对账。已打开且有未保存输入的文档只显示“有新版本”，不替换缓冲区。离线可读取已有缓存和暂存新版本。任务绑定原对象和基线，重连后按 §3.3 处理分歧。在确认前始终标明“已暂存到本机，待上传”。
- **恢复**　选定某次保存，可只读打开、另存副本或恢复为新版本。确认框显示文件、来源版本、预期当前版本及影响，默认取消。提交前重读当前分支，变化时保留选择并要求复核。多分支时先显示所有候选。查看或另存旧版均不改变原件。恢复完成后聚焦新版本，通知其他窗口。删除、缺版、空间不足和权限失效分别给出找回、重试、迁移或重新授权入口。
- **跨平台与任务**　Windows、macOS、Linux 沿用 §8.2 控件和键盘要求。未知总量不显示虚假百分比。一个操作 ID 只有一个后台任务。取消后保留已核验的进度，重启可继续。退出文件空间前列出未完成保存，允许先完成或安全导出，再撤销绑定。恢复本机备份或切换 profile 时暂停任务、撤销旧句柄，复核空间后才允许续传。

核心在 `src-tauri/src/commands/storage.rs` 暴露 `storage_locations / storage_connect / storage_open_space / storage_list / storage_stat / storage_save / storage_open / storage_history / storage_restore / storage_move / storage_remove / storage_resolve / storage_job / storage_cancel`。同步设置的授权入口也调用同一 `storage_connect`。前端 `src/lib/storage.ts` 传受限来源或目标句柄、逻辑 ID、操作 ID、预期版本和分页信息。大文件在 Rust 侧传送，禁止把全部内容用 Base64 放进 JSON。插件使用宿主授予的受限数据流。`taomni://storage-changed {spaceId, objectId?, jobId?, revision}` 只触发已授权窗口重读，状态里不带文件内容、完整路径、恢复材料或云端凭据。

## 9. 决策、工作包与验收

| 决策 | 结论、代价与来源 | 对应工作 |
|---|---|---|
| DEC-01 飞书的数据形态 | 用户已定。Notes 只通过 Taomni 编辑，云盘只存密文，放弃飞书原生文档直接编辑，便于跨后端迁移 | AC-01/03，TASK-01/03，V-01/03 |
| DEC-02 MFA 范围 | 用户已定。TOTP 含种子同步，HOTP 留本机，保留离线出码和已有计数器语义 | AC-04，TASK-04，V-04 |
| DEC-03 位置设置 | 待选。推荐设置图 V1 的 A，共用默认位置，逐数据集独立加入、授权和暂停。B 可按模块选位置，增加配置和验证成本。底层都支持多位置 | AC-05，TASK-05，V-05 |
| DEC-04 同步协议 | 设计选择。每台设备独立追加、按因果关系合并，适配无条件写的云盘。代价是保留历史与扫描成本。整库覆盖无法保留离线双方的写入，集中协调服务会增加部署要求 | AC-02/06，TASK-02/06，V-02/06 |
| DEC-05 安全与使用对象 | 设计选择。按单人多端、数据集独立恢复码设计。可单独加入 Notes，代价是用户要另存恢复材料。首版无团队权限管理 | AC-01/04/05，TASK-02/04/05，V-01/04/05 |
| DEC-06 统一存储 | 用户已定。支持普通文件及其他模块，当前仅设计并以飞书为第一个后端。共享授权、作用域、字节与版本接口，后续扩展后端 | AC-07/08，TASK-07/08，V-07/08 |
| DEC-07 版本控制 | 用户要求版本控制，飞书能力匹配时可直接用。建议按 §7.2 逐项启用，逻辑历史统一，缺少原生条件时多存不可变对象。恢复追加新版本 | AC-09/10，TASK-09/10，V-09/10 |
| DEC-08 普通文件保护 | 用户已选文件图 V2。按文件空间选择，默认 A 加密，可选 B 直接下载原件。B 会暴露名称与历次原文。Notes、MFA 不受影响 | AC-08/09/10，TASK-08/09/10，V-08/09/10 |

### 9.1 实施顺序

| 工作包 | 依赖与落点 | 完成条件 |
|---|---|---|
| TASK-08 通用存储契约 | 最先落地 `storage/{scope,provider,jobs,connections}`、宿主限权 API 与内存测试适配器。先写必需契约，再补可选能力 | AC-08 / V-08。无业务模块即可保存字节，隔离目录，断点可恢复，未声明能力明确失败 |
| TASK-01 飞书连接及存储验证 | 与 TASK-08 同步提取共用连接。`storage/providers/feishu/`、`backup/feishu/`、`backup/{jobs,credentials,network}.rs`。保留备份兼容外观，建立独立测试目录 | AC-01 / V-01。双端可列、读、追加、重试、重授权，旧备份和 IM 互不干扰 |
| TASK-10 飞书适配与版本验证 | 接 TASK-08、01。`storage/providers/feishu/` 和独立测试目录。小文件、分片与跨应用逐项验证。输出按场景的能力表 | AC-10 / V-10。基础能力通过即可用托管方式，原生版本按证据开放。缺失证据不能阻断托管路径 |
| TASK-09 版本服务与普通文件 | 接 TASK-08。`storage/{versions,files}`、`commands/storage.rs`、`src/lib/storage.ts`、编辑器入口、事件、翻译与 stub。接 TASK-10 做飞书端到端测试 | AC-09 / V-09。两种文件空间都可跨端保存、查历史、恢复与解决冲突，新的 profile 可独立重建文件列表 |
| TASK-02 协议与本地事务 | 接 TASK-08 的不可变对象契约。协议 crate、`sync/{engine,jobs,control}.rs`、内存和临时目录适配器。先通过双副本故障测试，再接飞书 | AC-02 / V-02。乱序、重复、断电和时钟偏差下收敛，已确认变更不丢失，冲突可重建 |
| TASK-03 Notes 首条完整链路 | 接 TASK-02。`notes/db/`、`notes/sync/`、AI 操作、`notesContentStore` 与窗口订阅。接 TASK-10 后做飞书验证 | AC-03 / V-03。两个独立 profile 完成离线编辑、冲突解决、删除及新机重建，原有编辑器和提醒行为保留 |
| TASK-04 签名 MFA 宿主 | 接 TASK-02。更新 `taomni-plugin-api/sdk/services` 对应 crate、`plugin/dispatch.rs`、`plugins/mfa`、`taomni-mfa-engine`、`mfaStore`。清单、权限、版本、锁文件、签名源校验和兼容合约同步调整 | AC-04 / V-04。不同 Vault 下 TOTP 同步成功，HOTP 未传出，锁定和停用不越权，现有单项导出及快照仍有效 |
| TASK-05 设置与多端交互 | 按 DEC-03 组织位置控件。接入 TASK-01 至 04，管理 `commands/sync.rs`、设置、状态、事件、翻译、浏览器 stub 和恢复流程 | AC-05 / V-05。建空间、加入、预览、取消、后台恢复和冲突处理全程可操作，无敏感信息进入状态事件 |
| TASK-06 备份集成与首期交付 | 接 TASK-01 至 05、08 至 10。`backup/{engine,plugins,restore}`、`runtime/bootstrap.rs`、插件生命周期、QA 目录与兼容性检查 | AC-06 / V-06。旧库迁移、启停、回滚、还原后均不误发布。完成跨平台验证并回填证据 |
| TASK-07 扩展后端（后续） | 共用 TASK-08、09、02 的契约测试。建议先用 OSS 和 MySQL 验证对象与关系两种模型，再接 SFTP、OneDrive、Google Drive。各自独立发布 | AC-07 / V-07。每个后端通过相同的文件、版本、数据集往返和故障用例，迁移失败原目标可继续工作 |

建议先让 **两台设备通过飞书保存同一份普通文件、读取旧版并恢复为新版**。同时通过共用对象契约跑通 Notes 离线合并，随后接入签名 MFA。第一期只交付飞书适配，其他后端停留在契约和映射设计。详细步骤、用例归属、三端计划与证据要求见[验收与回归用例](central-storage/verification.md#test-cases)。

**本轮交付范围**　仅完成源码调研和设计。没有改变生产逻辑、数据库、清单、权限、测试或真实云端资源。文档与图稿检查不等于完成产品测试。所有 AC、V 和真实服务兼容性均待实施后验证。
