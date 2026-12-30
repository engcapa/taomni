# HBase 公开状态组的受控部署与复核

此入口面向 Linux 上的一次性开发或测试任务。它使用独立 HTTPS 读取服务和 HBase 2.5 Java 客户端。主窗口能核对原始键与公开名称，原 Worker 只能收到已批准名称和布尔值的整组结果。原单一开关 `hbase.get`、多开关 `hbase.get_flags` 的权限、路径和令牌相互独立。

## 先选择适用场景

一个服务实例只负责一个不可变映射。原始信息存在部署端和本机目录。2～8 个指定行共享同一命名空间、表、列族 `pub` 和限定符 `enabled`。单元内容只能是 ASCII 的 `true` 或 `false`。公开名称和行键都必须各自唯一。每一项都要公开可读，包含该列中没有列入映射的其他行。HBase 的限定符权限覆盖整列，不能用这项功能读取含有任意私密数据的列。

选用受信、专门隔离的开发或测试集群。让管理员独立核实账号在其他对象、角色、用户组、代理、超级用户和数据管理层面的授权。服务会按全局、命名空间、表、列族和限定符共五层，各查询 READ、WRITE、EXEC、CREATE 和 ADMIN 五个结果。只接受最后一层的 READ 单项为真。此检查不能证明账号在其他对象上没有权限。

服务在一次原生连接内逐项读取全部行，再按相同顺序复读。后一次的值、时间戳必须与前次相同。每次 Get 前和最后一道复核都会检查原集群号、当前用户、授权和中断状态。任意缺项、权限不符或内容变化都会阻止整组交付。**多个行之间没有原子快照保证**，不能用此结果判断同一瞬间的多行一致性或推断两个采样点之间从未发生变化。

## 配置读取服务

部署方负责 HBase 2.5 客户端、Hadoop 配置、Kerberos 票据和服务证书。不要把该环境、密钥或服务端 classpath 放进桌面包。专用非 root 用户必须有直接的 Kerberos 登录，不接受代理用户。检查 `hbase.security.authentication=kerberos`、`hbase.security.authorization=true`、`hbase.rpc.protection=privacy`，关闭简单认证回退。配置文件、系统属性、TLS 私钥、DNS、服务目录和启动环境都必须由受信任的管理员控制。

服务使用 JDK 17 和经核验的 HBase 2.5 客户端。部署方可在隔离构建机上编译下列入口，`HBASE_CLIENT_CP` 指向固定版本的 HBase、Hadoop 依赖和配置。先核对实际补丁版本、签名、依赖、Kerberos、类路径与上游兼容性。

```bash
javac --release 17 -proc:none -cp "$HBASE_CLIENT_CP" -d "$classes" \
  scripts/agent-hbase/{FlagPolicy,FlagSetPolicy,FlagJobs,HBaseReader,FlagSetServer}.java
java -cp "$classes:$HBASE_CLIENT_CP" com.taomni.agent.hbase.FlagSetServer
```

各环境变量都以 `TAOMNI_HBASE_FLAGS_` 开头。不得通过命令参数、日志、工单或 CI 输出传递授权数据。

| 后缀 | 必要条件 |
| --- | --- |
| HOST、BIND | 小写且有域后缀的专用 DNS 名称，最长 63 字节。绑定回环或内网 IPv4，端口固定 9443。限制入站来源。 |
| SERVICE_ID、ENVIRONMENT、CLUSTER_ID | 32 位非全零小写十六进制服务标识。环境为 `development` 或 `test`。实际集群号必须为规范小写 UUID v4。 |
| PRINCIPAL、KERBEROS_PRINCIPAL | 短用户名形如 `hb_watch`，完整名形如 `hb_watch@EXAMPLE.TEST`。服务在每次授权时核对当前身份。 |
| NAMESPACE、TABLE、CELLS | 命名空间形如 `public_qa`，表名形如 `flags_demo`。例如 `status_build=flag_alpha,status_tests=flag_beta`。保持原顺序，不含空格。 |
| ROOT_PEM_FILE、KEYSTORE、KEYSTORE_PASSWORD | 私有根 PEM 和 PKCS#12 密钥库的真实绝对路径，以及独立注入的密码。根文件只含一份证书，密钥库只有一项，证书链须保留该根。 |
| ROOT_SHA256、CERTIFICATE_SHA256 | 根 PEM **原始字节**和服务端叶证书 **DER 编码**分别计算 SHA-256，使用小写十六进制。证书须覆盖明确登记的 HOST。 |
| TOKEN_SHA256 | 由管理员签发的单用途 HTTPS Bearer 令牌的 SHA-256。令牌为 64 位小写十六进制，只向获授权的本人安全交付原文。 |
| TARGET_REF | 本人主窗口从原目录选择登记项后显示的本机原始登记 SHA-256。独立对照已审核目录和会话后传给部署方。不要使用服务与有序清单的摘要代替它。 |
| RESERVATIONS | 非 root 服务用户独占的真实绝对目录，权限 0700。父目录及祖先归该用户或 root，拒绝组和其他人写入。要求支持 POSIX 文件身份和目录同步。 |

该服务仅处理固定路径 `/taomni/hbase/v2/flags`、空正文和预定标头。POST 仅启动本次指定读取，DELETE 仅请求中断同一操作。两者都需要同一身份、目标与有序清单。禁止前置代理改写标头或终止 TLS。保留独立的操作登记目录。每个新 ID 都会持久预留，已处理、先取消、重启或丢失回执的请求不能重放。不可在线清空目录。监测空间和异常请求数，在停用旧配置、撤销原令牌、排除在途操作并确认旧服务无法再使用后，由管理员按制度单独处置退役记录。

## 登记桌面目录

1. 使用主窗口原有 HBase Shell 测试会话，明确配置同一个主机、用户名、端口、`hbaseConnectionMode=rest`、`hbaseNamespace`、`hbaseRestPath=/taomni/hbase/v2/flags`、`hbaseAuthMethod=simple` 和 `dbSsl=true`。该配置只标识 HTTPS 端点。不得放入数据库口令、私钥、keytab、ZooKeeper、代理命令、跳板或转发设置。服务端才持有实际 HBase 账号。
2. 经批准的本机目录 `TAOMNI_ORCH_DATABASE_CATALOG` 中只登记准确的原会话和本机授权标识。每项须绑定既有 sessionId、credentialId，`engine=hbase`、`classification=public`、`serverMajor=0`，并保留 id、host、port、principal、environment。独立使用 `hbaseFlags`，禁止同时放入 `hbase`、SQL、Redis 或其他产品字段。核对同主机、账号、证书、身份或服务冲突。勿为旧单开关追加授权。
3. `hbaseFlags` 的完整键为 `serviceId`、`clusterId`、`rootSha256`、`certificateSha256`、`principalSha256`、`tokenSha256`、`namespace`、`table`、`family`、`qualifier` 和 `cells`。principalSha256 取完整 Kerberos 名称的 ASCII 字节。每项 cells 仅有 name、row，顺序和内容完全匹配 CELLS。使用 `TAOMNI_ORCH_HBASE_FLAGS_CA_PEM` 注入同一份 PEM 原文，不传目录或密钥。所有示例名只作说明，禁止直接采用源码中的测试令牌。
4. 由本人在原主窗口申请“核对 HBase 公开状态组”。批准独立任务后，选择原登记项，核对全部身份、状态组、代理和接收者。如果没有令牌，先保存服务授权并重新选择。仅保存到 Vault 不会启动读取。撤销授权时从 Vault 移除相应服务授权并联系部署方轮换。原集群、凭据或登记变动后必须重新复核。
5. 分别确认专用授权和整组分享。默认使用设置代理，也可单独选代理或直连。代理异常不能降级为直连。读取未完成时可申请取消。已就绪而未领取时可撤回。丢失回执时先刷新历史，勿重复请求。未确认停止时联系服务运维人员核对。不可据本机状态声称远端已停止。
6. 原 Worker 使用 `taomni-cli orchestration hbase-flags --operation-id <uuid> --lease-stdin --json` 领取一次，租约通过专用标准输入提供。只交付 operationId、action 和有序 flags，每项仅有公开 name 与布尔 value。无旧单开关回退、任意行、脚本、扫描、重试领取或业务写入权限。

## 独立验收

只有受控、隔离、可销毁的 Linux 托管环境才能准备此项验收。专用 QA 入口 `src-tauri/tests/fixtures/hbase-flags-session.py` 从 `src-tauri` 启动，依赖已核对摘要的同源 libtest 二进制、已运行的专用服务、隔离 HBase 和 Kerberos。它不安装服务，不创建用户，不授予数据库权限。测试主机 `flags.hb.test` 与 `unlisted.hb.test` 只能解析到 127.0.0.1。受信服务按原目录选择的标识接受固定 `hb_demo` 映射，`public_qa:flags_demo` 的 `pub:enabled` 中两行 `flag_alpha`、`flag_beta` 分别为 true、false。由部署方预置，不由 Worker 设置。测试变量使用 `TAOMNI_QA_HBASE_FLAGS_` 前缀，明确 DISPOSABLE 为 `isolated-kerberos`，另需 PIN、PORT、TOKEN、CA_PEM、LIBTEST 和 LIBTEST_SHA256。PIN 是精确的 hbaseFlags 对象。完整主机、会话与授权 ID 以该脚本中固定的 target 函数为准。

核验 16 组成功、拒绝和中断事件。额外从部署方采集双次 Get、顺序、角色、身份、停读和关闭连接证据。分别验收更换 Kerberos 身份、扩大列族权限、删除或改变单元、时戳变化、客户端失联、反向到达的取消、服务重启和重复操作号。通过原生主窗口与独立 CLI 复验多用户、Vault 轮换、领取前后撤销、丢失回执、一次性与恢复边界。保存源码、运行器、服务和产品版本摘要及脱敏结论，清理测试环境。禁止上传令牌、主机认证信息、行键、正文、单元值或原始访问日志。

HBase 2.5 接口依据可查 [Connection 的集群身份](https://hbase.apache.org/2.5/apidocs/org/apache/hadoop/hbase/client/Connection.html)、[Admin 的安全能力及权限](https://hbase.apache.org/2.5/apidocs/org/apache/hadoop/hbase/client/Admin.html)、[Get 的限定列与版本](https://hbase.apache.org/2.5/apidocs/org/apache/hadoop/hbase/client/Get.html)、[Table 的单行读取](https://hbase.apache.org/2.5/apidocs/org/apache/hadoop/hbase/client/Table.html)和 [Result 的返回内容](https://hbase.apache.org/2.5/apidocs/org/apache/hadoop/hbase/client/Result.html)。公开 API 文档不构成具体集群兼容、部署、授权或取消的验收证据。

## 同源码的两条托管路径

`.github/scripts/qa-orchestration-hbase-policy.sh` 在原 Java 约束之后单独核对 v2 的输入和整组返回。它只会生成临时 class 文件。

`.github/scripts/qa-orchestration-hbase-flags.sh` 只用于另行授权的隔离 Linux 环境。先在同一提交构建并独立核对测试二进制，再按 `src-tauri/tests/fixtures/hbase-flags-session.py` 配置短期环境。由非 root 用户在 `src-tauri/` 运行脚本并保留 16 份具名场景、服务审计与最小权限证据。禁止将站点配置、原始令牌、用户目录或任意真实行值写入日志。常规工作流不调用该脚本。
