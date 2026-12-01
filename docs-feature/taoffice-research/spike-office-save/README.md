# Office 保存保持性探针

三个探针验证设计文档 §4.2「手术式保存」的核心约束：保存后与本次操作无关的 OPC 部件必须保持未压缩字节一致，无操作保存不应改写内容。

| 文件 | 对象 | 类型 |
| --- | --- | --- |
| `zip-parts.mjs` | ZIP 部件读取与比较（按目录条目/文件部件分别统计） | 共用 |
| `probe-docx.mjs` | `@betteroffice/docx@0.6.1`：整包重存、文档级选择保存、会话保存、幂等性 | 运行探针 |
| `probe-pptx.mjs` | `@betteroffice/pptx@0.6.1`：no-op 保存、幂等性、单次文本编辑的部件影响面、provenance 摘要校验 | 运行探针 |
| `results-2026-11-29.md` | 首轮实测数据与结论 | 记录 |
| `xlsx-save-contract.md` | Excel 宿主保存路径的代码级保持性核验（Rust，未运行） | 代码核验 |

## 运行

仓库不引入这些依赖。在仓库外临时目录安装后，用环境变量指向包目录：

```powershell
$tmp = Join-Path $env:TEMP 'bo-hash-spike'
New-Item -ItemType Directory -Force $tmp | Out-Null
Set-Location $tmp; npm init -y; npm i @betteroffice/docx@0.6.1 @betteroffice/pptx@0.6.1

Set-Location <repo>
$env:BO_DOCX_ROOT = "$tmp\node_modules\@betteroffice\docx"
$env:PPTX_ROOT    = "$tmp\node_modules\@betteroffice\pptx"
node docs-feature/taoffice-research/spike-office-save/probe-docx.mjs qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx
node docs-feature/taoffice-research/spike-office-save/probe-pptx.mjs qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx
```

探针只读输入文件，不写回磁盘；错误只打印消息，避免 Node 打印压缩源码上下文。

## 边界

探针证明的是「保存路径改写了哪些 part」，不证明文档能被 Word/PowerPoint/WPS 正常打开，也不覆盖真实编辑的视觉结果与跨平台 CSP。V-04 语料应逐份运行并记录输入/输出 SHA-256。
