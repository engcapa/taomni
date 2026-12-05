# TaOffice Craft 历史托管回执复核 · 2026-12-05

以下是交接所列两次 native 运行的 Windows、macOS 分片记录。每份 `summary.json` 的 SHA-256 与同一分片 `runner_receipt.json` 登记值一致。两次运行都失败，16 个分片均报告 0 跳过。

| 运行 | Git 源 SHA | Windows | macOS |
| --- | --- | --- | --- |
| [47387779142](https://github.com/engcapa/taomni/actions/runs/47387779142) | `484015e29febb36c6fa9abd5fa93187e4cc15d1b` | 96 / 36 / 0 | 93 / 38 / 0 |
| [47452786107](https://github.com/engcapa/taomni/actions/runs/47452786107) | `c3e3105dd44f77d6dedfb2c7ddcc51e8e89524d6` | 95 / 37 / 0 | 89 / 42 / 0 |

表中计数依次为通过、失败和跳过。共享 PDF 用例 178 在第二次运行的 Windows 通过。macOS 进入另存后，系统辅助功能树未找到保存面板，失败页面仍显示 PDF 待保存。第一次运行的 178 执行于共享编辑器改动之前。

## 分片回执

各分片下载包含摘要、运行回执和失败用例截图。下表供重新定位原始文件。

| 运行 | 选集条目 | Runner | 回执 | 摘要 SHA-256 | 用例选集摘要 |
| --- | --- | --- | --- | --- | --- |
| 47387779142 | [macos-native-shard-1](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15904219321) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-001843-455807000` | `2d41be624ddf6d699a4fd6dbac1fc7bc260baf71a003b9d67ce32cc7566af25a` | `16061585cbdf6c72435340d06175c6d816061585cbdf6c72435340d06175c6d8` |
| 47387779142 | [macos-native-shard-2](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15904597701) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-002233-519756000` | `4bc014c09161211dad095d4a990cc676a166234bffd01679425fdf2115546c07` | `16061585cbdf6c72435340d06175c6d816061585cbdf6c72435340d06175c6d8` |
| 47387779142 | [macos-native-shard-3](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15903099113) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-001951-718617000` | `f010d8b17a1265d645c910c17fcded5a7f7f248feba937ef21ef63b4f15894b7` | `16061585cbdf6c72435340d06175c6d816061585cbdf6c72435340d06175c6d8` |
| 47387779142 | [macos-native-shard-4](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15903769661) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-001756-338527000` | `fa416121584af235c34c80cf9ce6b13ef6990dc7355d52d5a92022f76757d718` | `16061585cbdf6c72435340d06175c6d816061585cbdf6c72435340d06175c6d8` |
| 47387779142 | [windows-native-shard-1](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15903468624) | windows-2025 X64 | `receipt-run-20261205-002004-446426800` | `904bf74275e80ddd6d2957427022fc4a75cd61c04c2d85ff1c989cce5ad49a1c` | `f0816f07cfb26089a5d43a526518ca23f0816f07cfb26089a5d43a526518ca23` |
| 47387779142 | [windows-native-shard-2](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15905000250) | windows-2025 X64 | `receipt-run-20261205-001845-353189800` | `6c350d2e4b7d85ad469dceb04614df857e72462174fa1f5c1dc238fdc63c2377` | `f0816f07cfb26089a5d43a526518ca23f0816f07cfb26089a5d43a526518ca23` |
| 47387779142 | [windows-native-shard-3](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15904457759) | windows-2025 X64 | `receipt-run-20261205-001845-397015900` | `3b94eb1aa54d0140595589465b16f6672a971fa006d15a4e9a707b9836753afe` | `f0816f07cfb26089a5d43a526518ca23f0816f07cfb26089a5d43a526518ca23` |
| 47387779142 | [windows-native-shard-4](https://github.com/engcapa/taomni/actions/runs/47387779142/artifacts/15903869286) | windows-2025 X64 | `receipt-run-20261205-002351-484572500` | `e36a8e2bcd5f8e25589ca6993d07747301af005b8cc28d9e865cd2c3580b9b2f` | `f0816f07cfb26089a5d43a526518ca23f0816f07cfb26089a5d43a526518ca23` |
| 47452786107 | [macos-native-shard-1](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15906347267) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-005148-856853000` | `7c03e3f4cfbb76a21f590a9e1e1eb081081e5b1ee7eedb69906ecff505d16683` | `6304a80e83afe28c3651fd5b290548266304a80e83afe28c3651fd5b29054826` |
| 47452786107 | [macos-native-shard-2](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905392808) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-005134-825259000` | `5783e227dae1d2fd900ad88bd36960c441218714df2220ac921d82b622c3f25c` | `6304a80e83afe28c3651fd5b290548266304a80e83afe28c3651fd5b29054826` |
| 47452786107 | [macos-native-shard-3](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905892341) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-005141-529642000` | `c2f2a6239dcfae7285cfb149dba4d1395b71ccf86c4fece3dca40bb3569cab01` | `6304a80e83afe28c3651fd5b290548266304a80e83afe28c3651fd5b29054826` |
| 47452786107 | [macos-native-shard-4](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905412895) | macos-15 ARM64 20261130.0572.1 | `receipt-run-20261205-005118-647740000` | `a60adb50acbd3ebae54b8b5f7c21f03ccf4378c743e681a7d6eb4b38c6afa86d` | `6304a80e83afe28c3651fd5b290548266304a80e83afe28c3651fd5b29054826` |
| 47452786107 | [windows-native-shard-1](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905047382) | windows-2025 X64 | `receipt-run-20261205-004101-862477400` | `13f01e1c636cf764e119c943fce2071c8c09f6a755ed045c7d01ab9d1b8601c5` | `f3905ee216f3eaa6a6c50bb7bc59400cf3905ee216f3eaa6a6c50bb7bc59400c` |
| 47452786107 | [windows-native-shard-2](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905681984) | windows-2025 X64 | `receipt-run-20261205-004032-058370800` | `0f7495d03459d63b0f0b1f040b12f0a442609773a0aaefebda108b0c027e8472` | `f3905ee216f3eaa6a6c50bb7bc59400cf3905ee216f3eaa6a6c50bb7bc59400c` |
| 47452786107 | [windows-native-shard-3](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15906295924) | windows-2025 X64 | `receipt-run-20261205-004056-350778500` | `590bad0ad836b08f2251529eaed6c8e25ce145f6bb5df12af1f6431ffec1b57a` | `f3905ee216f3eaa6a6c50bb7bc59400cf3905ee216f3eaa6a6c50bb7bc59400c` |
| 47452786107 | [windows-native-shard-4](https://github.com/engcapa/taomni/actions/runs/47452786107/artifacts/15905702614) | windows-2025 X64 | `receipt-run-20261205-004518-225595500` | `17427ed0e4bb9f6bccd03cc66e88916eb4a4dd651288e1a28bc52e6d88cacf49` | `f3905ee216f3eaa6a6c50bb7bc59400cf3905ee216f3eaa6a6c50bb7bc59400c` |

## 失败步骤

步骤编号按执行时用例从 1 开始计。失败截图位于对应分片的 `run-*/<用例 ID>/failure-native.png`。

| 用例 | 归属 | 47387779142 Windows | 47387779142 macOS | 47452786107 Windows | 47452786107 macOS |
| --- | --- | --- | --- | --- | --- |
| `TC-EXPLORER-013` | explorer | 通过 | 32 `assert_items` | 通过 | 32 `assert_items` |
| `TC-FILE-OPEN-006` | file | 通过 | 通过 | 通过 | 16 `assert_items` |
| `TC-MOBILE-013` | mobile | 通过 | 15 `mobile_service_probe` | 通过 | 通过 |
| `TC-TAOFFICE-034` | taoffice-pdf | 20 `press` | 20 `press` | 20 `press` | 20 `press` |
| `TC-TAOFFICE-040` | taoffice-ppt | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-054` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-060` | taoffice-ppt | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-069` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-071` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-073` | taoffice-excel | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-074` | taoffice-pdf | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-076` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-078` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-080` | taoffice-pdf | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-082` | taoffice-ppt | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-084` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-086` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-088` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-090` | taoffice-excel | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-092` | taoffice-pdf | 24 `assert_focus_on` | 24 `assert_focus_on` | 24 `assert_focus_on` | 24 `assert_focus_on` |
| `TC-TAOFFICE-094` | taoffice-excel | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-096` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-098` | taoffice-excel | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-100` | taoffice-pdf | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-102` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-104` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-106` | taoffice-excel | 18 `wait_for` | 18 `wait_for` | 18 `wait_for` | 18 `wait_for` |
| `TC-TAOFFICE-112` | taoffice-word | 19 `press` | 19 `press` | 19 `press` | 19 `press` |
| `TC-TAOFFICE-114` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-119` | taoffice-word | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-TAOFFICE-125` | taoffice-workspace | 93 `assert_visible` | 91 `assert_focus_on` | 93 `assert_visible` | 93 `assert_visible` |
| `TC-TAOFFICE-129` | taoffice-word | 通过 | 通过 | 85 `wait_for` | 85 `wait_for` |
| `TC-TAOFFICE-140` | taoffice-word | 19 `press` | 19 `press` | 19 `press` | 19 `press` |
| `TC-TAOFFICE-142` | taoffice-ppt | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` | 20 `wait_for` |
| `TC-TAOFFICE-150` | taoffice-word | 19 `press` | 19 `press` | 19 `press` | 19 `press` |
| `TC-TAOFFICE-175` | taoffice-word | 通过 | 通过 | 通过 | 31 `assert_office_package` |
| `TC-TAOFFICE-178` | taoffice-pdf | 通过 | 通过 | 通过 | 32 `native_file_dialog` |
| `TC-UIC-035-tab-overview-modal` | uic | 通过 | 通过 | 通过 | 2 `click` |
| `TC-UIC-DLG-excel-find-native` | taoffice-excel | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-UIC-DLG-pdf-protection-native` | taoffice-pdf | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-UIC-DLG-pdf-split-native` | taoffice-pdf | 19 `press` | 19 `press` | 19 `press` | 19 `press` |
| `TC-UIC-DLG-ppt-picture-align-native` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
| `TC-UIC-DLG-ppt-slide-show-native` | taoffice-ppt | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` | 19 `wait_for` |
