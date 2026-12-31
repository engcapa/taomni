# 指定对象版本的公开值

只为已获得本人审批的 Linux Worker 分享已知公开的整数和布尔值。例如，测试团队可发布一个构建状态文件，只允许对应 Worker 取得可用数量和是否稳定。应用会读取批准版本的完整小文件。若文件可能含有敏感内容，勿登记。

## 登记前的独立证据

1. 从发布记录核实精确对象名、服务商、区域、账户、桶或容器、版本 ID、强 ETag、原始字节数和 SHA-256。记录须来自部署方控制的可信来源。ETag 只用来核对指定版本，内容校验使用独立的 SHA-256。应用不从当前对象自动取值填入批准。
2. 部署方按服务自己的权限系统限制读取者，只给出明确需要的只读权限。S3 的指定版本读取需要版本读取权限。MinIO 托管样例另以 s3:versionid 限制版本。Azure 使用原有 Vault bearer 和 Block Blob。应用不会遍历服务端 IAM，也不能证明当前身份未获其他权限。若组织要求服务端逐版限权，需另行取得服务端证据，无法提供时勿启用。
3. 现有保存会话、凭据类型、端点、区域、主体和私有 CA 规则见 [R198–R201](rounds-198-201.md)。同一 AWS 访问键不可改挂另一桶域名，同一主机的相同登录不可经端口变化绕过原身份。不能复用另一服务商或另一种对象操作的批准。
4. 本能力在 TAOMNI_ORCH_STORAGE_CATALOG 中使用 classification 为 public 的独立条目。仅限 test 或 development。老的对象操作维持原分类。不要把生产数据仅靠重新分类纳入本入口。

下例展示 Azure 条目的结构。编号、账户、版本和 ETag 仅为示例，不能用于服务验收。发布的示例正文是 UTF-8 编码的一行，最后没有换行，61 字节。长度和摘要按下列原始字节计算。

~~~json
{"release":{"metrics":{"units":42},"status":{"stable":true}}}
~~~

~~~json
[{
  "id": "qa_release",
  "sessionId": "feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
  "credentialId": "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
  "classification": "public",
  "environment": "test",
  "engine": "azure",
  "principal": "exampleaccount",
  "host": "exampleaccount.blob.core.windows.net",
  "port": 443,
  "object": {
    "provider": "azure",
    "bucket": "reports",
    "prefix": "approved/",
    "key": "approved/Q1.json",
    "verify": {
      "bytes": 61,
      "sha256": "a8979a2cf1205b8e645f95348b1a973b9ef995eda307fea58b1ce72510af0f00"
    },
    "paths": {
      "versionId": "2026-04-07T19:20:21.1234567Z",
      "etag": "\"0x8DA76B16217994C\"",
      "select": [
        { "name": "count", "segments": ["release", "metrics", "units"], "kind": "integer" },
        { "name": "ready", "segments": ["release", "status", "stable"], "kind": "boolean" }
      ]
    }
  }
}]
~~~

## 兼容子集

| 服务 | 入选条件 | 请求和响应证据 |
|---|---|---|
| Amazon S3 | 固定桶区域域名、12 位桶主账户、区域、Vault 中的服务密钥。版本 ID 为 8–256 个 ASCII 字母、数字、点、下划线、波浪号、加号、斜杠、等号或连字符 | [GetObject](https://docs.aws.amazon.com/AmazonS3/latest/API/API_GetObject.html) 的 versionId，签署 If-Match 和桶主账户条件，返回唯一的 x-amz-version-id 和 ETag |
| MinIO | 路径式桶、固定 HTTPS 根证书、区域。版本 ID 限小写 RFC 4122 UUID v4。开通[版本管理](https://docs.min.io/aistor/reference/cli/mc-version/mc-version-enable/)，按[访问策略](https://docs.min.io/aistor/administration/iam/access/)另行核验读取者 | 与 S3 相同的版本与条件读取，独立核对 [mc stat](https://docs.min.io/aistor/reference/cli/mc-stat/) 和 [mc cat](https://docs.min.io/aistor/reference/cli/mc-cat/) 读到的目标版本 |
| Azure Blob | 标准账户域名、已启用[版本管理](https://learn.microsoft.com/en-us/azure/storage/blobs/versioning-overview)的 Block Blob、Vault 中的 bearer。版本 ID 为精确 UTC 日期时间，固定七位小数和大写 Z | [Get Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/get-blob) 服务版本 2021-12-02，使用 versionid 及 If-Match，要求 x-ms-version-id 和 ETag。另见[返回的版本 ID](https://learn.microsoft.com/en-us/dotnet/api/azure.storage.blobs.models.blobdownloaddetails?view=azure-dotnet) |

以上是应用接受的严格子集。两种 S3 服务只接受带双引号的 32 位小写十六进制 ETag。Azure 接受带双引号的 0x 后接 15 或 16 位大写十六进制数。弱验证器、分段 ETag、缺版本头、不同服务商的版本头并存、复制状态和重定向均拒绝。上游手册说明接口语义，具体服务部署还需托管验收。

每个条目限一份已知原始字节数和 SHA-256 的 .json 文件，1–16,384 字节。要求 Content-Length 精确、媒体类型 application/json，可带 charset=utf-8。1–16 项按公开名严格升序登记。每项路径由 2–4 个名称组成，名称和公开名均使用[平面字段同一规则](rounds-591-595.md)。不接受数组索引、通配符、JSONPath、键转义、重复键、重复目标、祖先冲突、缺失项或额外项。整棵树必须恰好由已登记项目构成。整数限定为 ±9,007,199,254,740,991 以内的标准十进制，拒绝负零、浮点、指数。布尔值限 JSON 的 true、false。

## 使用与撤回

在原主窗口选择新任务，勾选申请读取指定版本的嵌套公开值。计划批准仅允许申请。原执行者处于活动状态时，选择已登记对象及连接路径，核对版本、ETag、长度、摘要和每条映射。逐项切换并明确勾选，然后确认使用已保存凭据读取该版本，再确认一次性共享公开名称和值。任一项未批准即不能读取。取消、超过 60 秒、换任务或切换授权后须重新核对。

原 Worker 使用原派发租约和唯一操作编号，通过标准输入传入租约。命令只接受指定操作，不带文件名、路径、版本或网络参数。

~~~text
taomni-cli orchestration object-paths --operation-id <uuid> --lease-stdin --json
~~~

结果包含 operationId、action 及有序 fields。示例正文只会投影 count 对应的 42、ready 对应的 true。路径字符串、源端点和未解释的 JSON 不随结果发送。最多 90 秒内领取一次。读取中可申请取消，未领取结果可撤销。遇到失联、锁定、重启或回执丢失先刷新原任务的历史。领取已用不证明对端已收到，不重放。

## 仅限隔离验收

保留原有 storage-session.py 的普通八例与平面字段五例。新增的独立托管调用只在受控 Linux 环境内启动临时 MinIO，设置本次调用的 TAOMNI_QA_OBJECT_PATHS=versioned-loopback。由部署测试夹具写入明确的一次性测试数据并验证版本读取策略。产品操作只有 GET。宿主脚本按原临时目录和容器生命周期清理，日志应只含场景名和测试结果。

托管测试 orchestration_native_storage_versioned_public_paths_are_atomic_and_single_use 逐项运行 historical、wrong_tag、forbidden_version、mismatch、duplicates、array、extra、incomplete、after。应先后核对同一历史版，即使另一版本已成为当前对象也不能串用。错误 ETag、摘要、键集合和类型必须失败。无版本权限的读取被拒绝。保留原版和最新版未改变的读回证据。

另外采集真实权限、条件请求、代理故障、TLS、Vault 撤回、主窗口失效、收到半个响应后中断、原租约领取、回执丢失和重启的证据。MinIO 不替代 AWS 或 Azure。若服务不支持所需授权条件、返回头或工具版本，保持拒绝，记录部署版本和缺失证据。不得在证据中保存密钥、签名 URL、服务令牌、对象原文或真实标识。
