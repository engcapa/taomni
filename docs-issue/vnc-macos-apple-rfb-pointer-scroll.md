# VNC 连接 macOS 屏幕共享：右键失效与滚轮几乎不动

范围：Taomni VNC client 连接 macOS 14 自带的屏幕共享（`screensharingd`，宣告 `RFB 003.889`）时，连接和双向剪贴板正常，但右键无效、鼠标滚轮滚动极慢；连接 TigerVNC / vino 等标准 VNC 服务器时右键和滚轮正常。修复基于 `main`（`f5c952ea3`），只影响 `apple_rfb` 会话，标准服务器保持原路径。

## 根因

macOS 在客户端回显 `RFB 003.889` 后切换到 Apple 的指针语义，而客户端仍按标准 RFB 掩码发送：

1. **按键位交换**：标准 RFB 中 bit 1（`0x02`）是中键、bit 2（`0x04`）是右键；Apple 3.889 中 bit 1 是右键、bit 2 是中键。客户端发送标准右键掩码 `0x04` 时，Mac 收到的是中键（在编辑器中表现为左键/无菜单）；发送中键 `0x02` 则触发右键菜单。真机探测确认：`0x05` 指针事件掩码 `0x04` 不弹上下文菜单，掩码 `0x02` 正常弹出。
2. **滚轮每格只有 1 像素**：Apple 3.889 的 `0x05` 指针事件把滚轮位 `0x08`/`0x10` 映射为 `CGEventCreateScrollWheelEvent(..., kCGScrollEventUnitPixel, ...)`，每个 press/release 对只滚动 ±1 像素。客户端原先每个滚轮格发送一对 `0x05` 掩码（与 TigerVNC/vino 相同），于是 Mac 上几乎不动；真机测量连续 5 格只移动 5 像素。macOS 屏幕共享自己的查看器改用 `0x17` kind 11 ScrollWheel 消息携带行/点增量，真机发送 `deltaY = -10`（1 行 / 10 点，非连续滚轮）时编辑区滚动约 40 像素。

## 修复

- `src-tauri/crates/taomni-vnc-engine/src/rfb/apple_input.rs`（新增）：Apple 3.889 指针/滚轮翻译。
  - `apple_button_mask`：交换标准 RFB 的 bit 1 与 bit 2，bit 0/7 保持不变。
  - `split_pointer_mask`：把标准滚轮位 `0x08`/`0x10`/`0x20`/`0x40` 拆成保留按键与 Apple 点增量（上 `+10`、下 `-10`、左 `+10`、右 `-10`）。
  - `build_scroll_wheel_message`：58 字节 `0x17` version 1 kind 11 消息（i16 行增量、i32 16.16 行增量、i32 点增量、phase/momentum/count/flags 为 0、x/y），每格 10 点 = 1 行。
- `src-tauri/crates/taomni-vnc-engine/src/rfb/writer.rs`：`RfbWriter::send_pointer_event` 在 `apple_rfb` 时先发送带 Apple 编号、去掉滚轮位的 `0x05` 指针事件，有滚轮位时再追加 `0x17` ScrollWheel；非 Apple 服务器仍写原始标准掩码与滚轮位。
- 前端与 WebSocket 协议不变，仍使用标准 RFB 掩码，其他服务器路径不受影响。

## 测试与用例

- Rust 单元测试 `rfb::apple_input::tests`：按键位交换、滚轮位到点增量、58 字节布局（行/16.16/点增量、水平轴优先、x/y）。
- Rust 回环测试 `rfb::apple_tests`：Apple 会话下左/右/中键与滚轮的实际线上字节；标准会话保持原始掩码与 `0x05` 滚轮位。
- QA fixture `vnc_apple_clipboard.py` / `vnc_fixture_server.py` 解析并记录 `0x17` kind 11（`apple_scroll` 事件）。
- QA 新增通用 `mouse_wheel` verb（browser 用 Playwright，native 用 W3C WebView wheel 动作），带 `test_mouse_wheel.py` 覆盖；新增 native 用例 `TC-161-vnc-apple-rfb-pointer-scroll-native.testcase.yaml`（`modes: [native]`，在 Apple RFB fixture 会话中验证左键 `mask: 1`、右键 `mask: 2`、滚轮上/下方向 `apple_scroll` 的 `line_y`/`fixed_line_y`/`point_y` 与连接保持），并登记到 `ci/policy.yaml`；`feature-list.md` 9.5 记录该行为。`TC-160` 保持双向剪贴板职责。

## 本地验证

- `cargo test -p taomni-vnc-engine --lib`：新增与相关 114 项通过（另有既存 `ws::tests::cancelling_during_websocket_handshake_closes_the_connection` 在干净 main 上同样失败，与本改动无关）；`cargo test -p taomni-plugin-vnc-client` 通过。
- `cargo fmt -p taomni-vnc-engine` 已应用；`cargo fmt -- --check` 全仓仍有 vendor 等既存差异。
- Python `test_mouse_wheel`、`test_vnc_required` 15 项通过；fixture 端到端脚本确认日志含 `pointer mask: 2` 与完整 `apple_scroll` 字段。
- `pnpm check:refactor`、`python -m qa_ui_auto.audit --gate`、`qa_ui_auto.ci plan --scope selected --case-ids TC-160` 通过。
- 真机 macOS 14 屏幕共享（1920×1080）探测：`RFB 003.889` + ARD 登录后，`0x05` 掩码 `0x02` 弹出右键菜单、掩码 `0x04` 不弹出；`0x17` `deltaY=-10` / `flags=0` 滚动约 40 像素（此前 5 格 `0x05` 仅 5 像素）。
