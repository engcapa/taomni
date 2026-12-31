# Linux x64 CEF 158 的 Iris 空白页诊断

仅适用于本次固定的 Intel HD 530 环境，PCI ID 为 `8086:1912`，设备为
`/dev/dri/renderD128`，另需 `card1` 对应的 sysfs 元数据。只向 CEF 挂入一个渲染节点。
工作区和私有资料目录必须分开。不要使用生产浏览器的资料或宿主桌面的授权文件。

## 构建和运行

本地准备以下三个绝对路径。各脚本均不下载依赖。

* `CEF_CACHE` 包含 `surface/sdk.py` 固定的 linux64 minimal SDK 归档。
* `MESA_ARCHIVE` 是 Mesa 25.2.8 官方 tar.xz。构建脚本核对 SHA-256，
  只构建 Iris 硬件驱动。仅调整 Mesa 工作队列，延迟编译线程到首次任务，
  使用系统默认线程调度和亲和性。不要安装到宿主系统。
* `WESTON_USR` 是已核验并解包的 Ubuntu Weston 13 及依赖的 usr 目录，
  内含 `bin/weston`、`bin/wayland-info`、`libweston-13` 的 X11 后端和 kiosk shell。

本机需要可执行临时目录、非 root 用户命名空间、bwrap、Xvfb、Xwayland、
xauth、xdpyinfo、dbus-run-session、系统 Python 3.12 的 GTK 3 和 Cairo 绑定。
构建需要 CMake、Ninja、C++20、EGL 和 GL 开发包以及 Mesa 的 Meson、LLVM 18、
Clang、libclc、SPIR-V、libdrm 和 GLVND 等构建依赖。回执还会验证本机
LLVM 库映射位置。其他发行版、GPU、SDK 或驱动版本应单独复核。

在仓库根目录下，以干净的本地提交运行。临时密钥仅签署本次 QA 运行树，
在启动前删除。驱动包独立核对映射摘要和运行前后清单，未取得发行签名。

```bash
set -euo pipefail
umask 077
base="$PWD/qa-ui-auto-tests/native/browser-v2"
work=$(mktemp -d)
sdk=$(/usr/bin/python3 -B "$base/surface/sdk.py" "$CEF_CACHE" linux64 "$work/sdk")
bash "$base/linux/iris/build-driver.sh" "$MESA_ARCHIVE" "$work/mesa"
cmake -G Ninja -S "$base/linux/iris" -B "$work/native" -DCEF_ROOT="$sdk" \
  -DCMAKE_BUILD_TYPE=Release -DUSE_SANDBOX=ON -DTAO_BLANK_ONLY=ON
cmake --build "$work/native" -j6 --target taomni_cef_qa taomni_cef_host_qa surface_commands
ctest --test-dir "$work/native/surface" --output-on-failure
PYTHONPATH="$base/surface" /usr/bin/python3 -B - "$work/native" "$sdk" <<'PY'
from pathlib import Path
import sys
import hosted_blank
root, sdk = map(Path, sys.argv[1:])
image = hosted_blank.linux_image(root, sdk)
hosted_blank.sign(root, image)
(root / "manifest.json").write_bytes(hosted_blank.manifest(image))
PY
/usr/bin/python3 -B "$base/linux/iris/matrix.py" --tree "$work/native/image" \
  --proof "$work/native" --driver "$work/mesa/iris" --weston "$WESTON_USR" --output "$work/results"
/usr/bin/python3 -B "$base/linux/iris/review.py" "$work/results" "$work/native" \
  "$(git rev-parse HEAD)" >"$work/review.json"
```

## 证据边界

1. 直接启动的固定客户端只接受 `about:blank`。GPU 服务先进入新的用户、
   网络、PID 和挂载命名空间，以本地 PID 视角挂载只读 procfs，随后清空能力。
   守护进程不保留能力。进入 CEF 前检查单线程、非特权和附加服务过滤，
   准备无窗口 EGL 显示，不创建绘图上下文。CEF 保留早期 GPU 沙箱、
   初始化失败致命处理和看门狗。没有视频，禁用视频解码预热以排除第二个 DRM 客户端。
2. 控制端保留首帧后的首次拒绝。验证进程世代和命名空间所有者后，
   通过 pidfd 通知两个 zygote 单向清权，只允许收尾和等待现有子进程。
   禁止新建渲染进程。第二道附加过滤仍不计作 Chromium 自身过滤。
   通过 guardian 所持 pidfd、内核套接字凭据、方向及进程关系交叉复核 broker。
   原始角色和共享命名空间拒绝始终保留。
3. 首帧为 800 × 500，三个后续尺寸依次为 832、800、832 × 500。
   每次都要求独立回绘确认、原 GPU 进程同一 DRM 客户端的渲染时间严格增加。
   汇总增量只计算后三次采样的末值减首值。检查其余所有进程均未持有 DRM 设备。
4. CEF 使用无窗口 Ozone，隔离的 GTK 进程只接收已核验的首帧并确认映射和绘制，
   然后等候 CEF 退出。X11 使用私有 Xvfb，XWayland 和原生 Wayland 使用
   Weston 的 Pixman 合成。显示端无渲染节点，不能作为硬件证据。
   退出时同时检查 CEF 事件、退出码、清理前后进程数、窗口销毁和显示服务退出。
5. 三条显示路径各三轮，任何缺口、线程冲突、软件回退、重复服务、
   缺少 GPU 工作量或强制清理都要保留原始 JSON 和日志。复测使用新目录。
   本诊断不生成 `TAOMNI_QA_CEF_LINUX`，不授权工作台页面、动态导航或产品发布。
