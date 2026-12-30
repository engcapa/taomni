# Linux CEF 签名安装与进程实测

各次结果分别绑定清单、安装器输入和原始收据。摘要均为 SHA-256。沿用[隔离原型的安装、运行和复核规则](cef-linux-observations.md)，平台是否获准以 [G-CEF-01](g-cef-01-review.md#linux-controls) 为准。签名仅用于本地 QA，未修改产品信任根。

<a id="linux-faults-1"></a>
## 02A · 十项完整签名包拒绝及恢复 · 2026-12-30

Linux x86_64，`ee73da7e2`，[原型 15 同一清单](cef-linux-observations.md#linux-signed-15) `fad6e6bfba027453d52f20aff83fd424c417dad422f3cb475547df9e4ef253c6`。`cef-faults1` 从 12:30:22 到 12:59:39 UTC，收据 `a192d6270b2256150ac9a2b2ca1b37325a49b2c691bec8e508ae35dc34376128`。用单独保存的摘要和 `fault_records.py` 复核了收据、日志及各次拒绝。

1. 初装 `0.0.1-qa.1`，归档 `3ea062d21715eb80578b2d20a211611f0e5182565ebda3dd6c4052f54f2e681d`。
2. [三项通用验证、七项 Linux 入库检查](cef-linux-observations.md#linux-signed-refusals)均在预期阶段拒绝。每次另起安装器进程核对活动指针不变、新版本不存在、原数据仍在。没有把校验器崩溃或通用签名错误算作指定拒绝。
3. 使用相同目标版本 `0.0.2-qa.1` 正常升级，归档 `bd86341231353f34beb60ea7915457fbcc3e953b64550c91afac8bfc006a4d51`。两份健康包各 1,607,165,235 字节。回退、再次验证、重新物化及卸载后保留数据均通过。全程未启动 CEF。

`d48607c33` 的安装器 3,242 个输入与本轮一致。`linux-cef-inputs85` 在外层用户映射中无法验证临时卷的 root 所属关系，按规则拒绝。`linux-cef-inputs85-host` 在原用户命名空间内由普通用户重放三份固定摘要。独立临时卷上实测写满（errno 28）、禁止执行和只读拒绝，恢复后通过。此为 TC-BV2-010 的前置核对，完整 Native 用例单独计数。
