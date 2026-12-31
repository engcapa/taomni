# Linux x64 CEF 158 的 Iris 空白页诊断

仅适用于本次固定的 Intel HD 530 环境，PCI ID 为 `8086:1912`，设备为
`/dev/dri/renderD128`，另需 `card1` 对应的 sysfs 元数据。只向 CEF 挂入一个渲染节点。
工作区和私有资料目录必须分开。不要使用生产浏览器的资料或宿主桌面的授权文件。

[2026 年 12 月 31 日的 Linux 原始失败与复测记录](../../../../../docs-feature/tao-browser-v2/cef-linux-iris-receipts.md)

[双入口清权、首帧与退出回执](../../../../../docs-feature/tao-browser-v2/cef-linux-iris-dual.md)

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
LLVM 及 GL、EGL、GLX、GLdispatch、GBM、DRM 六个系统库的映射。
需要 Landlock ABI 3 及以上、openat2、close_range、pidfd、带 TSYNC 的 seccomp 和带 fchmodat2 的 Linux 头文件。
broker 对照需要能在自己的子进程里把文件描述符软上限提高至 4097。
其他发行版、GPU、SDK 或驱动版本应单独复核。

在仓库根目录下，以干净的本地提交运行。临时 QA 密钥分别签署 CEF 运行树和
两种入口各自的输入清单。后者包含入口、Git 版本、CEF 清单及签名公钥摘要、预检程序、Iris 包、
LLVM 和六个系统库。私钥在启动前删除。这些签名均不授予发行权限。

```bash
set -euo pipefail
umask 077
base="$PWD/qa-ui-auto-tests/native/browser-v2"
work=$(mktemp -d)
sdk=$(/usr/bin/python3 -B "$base/surface/sdk.py" "$CEF_CACHE" linux64 "$work/sdk")
bash "$base/linux/iris/build-driver.sh" "$MESA_ARCHIVE" "$work/mesa"
cmake -G Ninja -S "$base/linux/iris" -B "$work/native" -DCEF_ROOT="$sdk" \
  -DCMAKE_BUILD_TYPE=Release -DUSE_SANDBOX=ON -DTAO_BLANK_ONLY=ON
cmake --build "$work/native" -j6 --target taomni_cef_qa taomni_cef_host_qa surface_commands iris_preflight iris_relay_test
chmod 500 "$work/native/iris_preflight"
bash "$base/linux/iris/check-scope-creation.sh"
bash "$base/linux/iris/check-broker.sh"
bash "$base/linux/iris/check-browser.sh"
ctest --test-dir "$work/native" --output-on-failure
PYTHONPATH="$base/surface" /usr/bin/python3 -B - "$work/native" "$sdk" <<'PY'
from pathlib import Path
import sys
import hosted_blank
root, sdk = map(Path, sys.argv[1:])
image = hosted_blank.linux_image(root, sdk)
hosted_blank.sign(root, image)
(root / "manifest.json").write_bytes(hosted_blank.manifest(image))
PY
iris="$base/linux/iris"
for topology in host direct; do
  proof="$work/$topology"
  mkdir -m700 "$proof"
  cp "$work/native"/{manifest.json,tree.sig,public.pem,iris_preflight} "$proof/"
  inputs=(--tree "$work/native/image" --proof "$proof" --driver "$work/mesa/iris" --topology "$topology")
  pin=$(/usr/bin/python3 -B "$iris/bind_inputs.py" "${inputs[@]}")
  echo "$pin" >"$proof/inputs.sha256"
  /usr/bin/python3 -B "$iris/matrix.py" "${inputs[@]}" --pin "$pin" \
    --weston "$WESTON_USR" --output "$proof/results" >"$proof/receipts.sha256"
  /usr/bin/python3 -B "$iris/review.py" "$proof/results" "$proof" \
    "$(git rev-parse HEAD)" "$pin" "$(cat "$proof/receipts.sha256")" >"$proof/review.json"
done
```

当前签名范围为 `linux-iris-blank-v6`。旧批次需用其原有源码回放。
两个入口使用同一份只读运行树。宿主入口额外把树内已签名的不可执行清单只读绑定到
`/opt/taomni-iris-host`，仅比对挂载点、权限和文件身份，清单内容不会用于加载驱动。
控制器与入口、宿主与浏览器使用独立的 Unix 顺序包连接，每个方向分别检查随机挑战、
角色、序号和内核发送者凭据。普通 QA2 或其他入口的应答均不适用。
观察器从握手到退出持有入口及浏览器的 pidfd，逐轮核对父进程、启动时间及通道所有权。
宿主只有在收到终止事件、成功回收浏览器并核对内层 EOF 后才能确认退出。
控制器还需验证外层 EOF、全部 pidfd 的退出状态及进程清单清空。

外层控制器独立记录进程退出码、原生显示回执、签名输入和放行标记。观察器只可提交
隔离环境内的约定字段。拒绝重复键、非整数计数、缺失或额外字段及越权覆盖。
分别保管输入摘要、输出摘要和当时的提交号。运行时仅向标准错误输出进度，
整批通过后才向标准输出写入包含预检、9 份 JSON 和 9 份日志的清单摘要。
回放时传入原先记录的两个摘要。文件缺失、追加、替换或系统图形库发生变化都会拒绝。

如需单独检查系统 Mesa，在编译后运行
`/usr/bin/python3 -B "$base/linux/iris/preflight.py" "$work/native/iris_preflight" --system`。
它只初始化 EGL 显示和检查设备、线程及权限，不启动 CEF，不创建 GL 上下文。
本机系统驱动启动了额外线程，探针返回 17，Python 命令返回 1。保留该失败。
矩阵仅使用显式指定且已签名的隔离驱动，并独立执行相同预检，不会自动更换驱动。

## 证据边界

1. 两种入口的固定客户端均只接受 `about:blank`。GPU 和网络服务分别进入独立的
   用户、网络、PID 和挂载命名空间，以本地 PID 视角挂载只读 procfs 后清权。
   GPU 在附加服务过滤下准备无窗口 EGL 显示，保留 Chromium 的早期 GPU 沙箱、
   失败即终止和看门狗。禁用视频解码预热，避免引入第二个 DRM 客户端。
2. 等待三次 renderer 启动请求和稳定的进程树，拒绝进程替换。直接入口 13 个进程，
   宿主入口 14 个。额外的宿主必须是单线程且不加载 CEF 与图形库，只持有标准流和两端通道。
   每次完整取证前按 50 ms 间隔观察线程和描述符列表，首次须连续 9 次相同，
   后续须连续 3 次相同，最多 40 次。读取时固定 fd 目录。任何正式采样缺失均拒绝，
   不暂停进程或覆盖失败。每次正式读取 DRM 前，须再次观察到连续 3 次相同的完整清单，
   才执行一次 DRM 正式读取。各次读取起止时间与回调、原生交付时间严格有序。
   正式读取中如有描述符关闭，拒绝整轮，禁止重读替代。
   开启 CEF 外部帧驱动，创建浏览器时即隐藏视图。首次授权前收到任何绘制回调
   都会使本轮失败。保留第一次采样中 zygote 的
   `CAP_SYS_ADMIN` 拒绝。核对命名空间所有者和进程世代后，通过 pidfd
   通知两个 zygote 永久清权并禁止再建 renderer。立即核对原线程、权限和过滤器层数，
   再进行耗时的驱动映射摘要计算，首次采样的 DRM 计数及所有拒绝项仍须保留。
   信号处理器复位本身不能证明清权。附加过滤不计作 Chromium 过滤。
   第一条 H 命令让浏览器通过 TSYNC 为整个线程组增加过滤层。只允许本机 pthread
   所需的 clone 标志，禁止 fork、vfork、执行新程序及创建或切换命名空间。
   只允许 Unix 套接字及本机 libudev 所需的精确 KOBJECT_UEVENT 监听参数。
   浏览器返回 `browser-locked` 后，再次检查所有线程和进程世代。
3. 两个守卫用 pidfd 核实。两个 broker 需核对套接字凭据、方向、进程关系、
   命名空间和额外的 seccomp 层。fork 回调关闭 DRM 描述符及所有编号不小于 4096
   的描述符，保留 Chromium 即将拆分的 IPC 对。其他槽位用 `/dev/null` 替换，
   防止重用 Chromium 仍跟踪的编号。每次检查只接受一个经核实的通道和空设备。
   Landlock 允许在服务私有的只读 procfs 枚举目录，拒绝打开其中的文件读取。
   两者都可操作临时共享内存，只有网络 broker 可写本轮两个临时缓存目录。
   额外过滤拒绝新建套接字、修改文件元数据、派生进程和发信号。
   broker 仍与所属服务共享命名空间。保留所有普通拒绝。
4. 清权后复核整个进程树，再发 F 命令。收到 `frame-enabled` 后才允许第一帧。
   第一张 OSR 回调必须交付 800 × 500 的纯白画面。核对同一 GPU 进程、
   唯一 DRM 客户端、驱动映射和严格增加的 i915 渲染计数，随后才交给 GTK。
   此后再依次请求 832、800、832 × 500，每次都要有新回绘和新 GPU 工作量。
   首帧用交付前的计数减清权后的计数，重绘用第三次减第一次。单位均为 ns。
5. CEF 使用 headless Ozone。独立的 GTK 进程核对首帧、窗口映射和绘制。
   X11 使用私有 Xvfb，XWayland 和原生 Wayland 使用 Weston 的 Pixman 合成。
   显示端无渲染节点，不能作为硬件证据。退出时检查 closed、shutdown、
   退出码、清理前后残留、窗口销毁和显示服务退出。
6. 两个入口各自对三条路径冷启动三轮。任何缺口、线程冲突、软件回退、缓存错误、重复服务、
   缺少 GPU 工作量或强制清理都要保留原始 JSON 和日志。复测使用新目录。
   本诊断不生成 `TAOMNI_QA_CEF_LINUX`，不授权工作台页面、动态导航或产品发布。

## 独立的内核约束对照

`check-scope-creation.sh` 在无 CEF、无显示、无渲染节点的用户命名空间中运行。
它检查清空能力的进程能否以 Chromium 158 的实际标志创建 PID 命名空间，
并比较服务创建时与服务过滤器生效后创建子进程的三组命名空间。
预期该探针观察到 `EPERM` 及普通 fork 的继承行为。探针成功仅说明复现了这些限制，
不计作浏览器的沙箱验收。正式观察器沿用独立身份、线程、命名空间及流量检查。

对固定版本 `5ff9b21a`，观察器分别记录 QA 入口层和清权层。内核报告的过滤器
数量不含安装者身份，不能用多出的一层证明 Chromium 已为 zygote 安装独立策略。
`zygote:unexpected-filter-stack` 表示实际层数与已核对的启动阶段不一致。
