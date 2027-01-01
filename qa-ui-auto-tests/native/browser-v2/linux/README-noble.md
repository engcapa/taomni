# Linux x64 普通签名启动与桌面回放

适用于固定的 CEF 158.0.7、Ubuntu 24.04 系列 Linux x64 库和隔离 QA 配置。
只使用一次性签名密钥。安装、桌面重开和普通启动的回执互不替代。
硬件首帧和实际渲染工作量另见 [Iris 诊断](iris/README.md)。

## 编译并核对候选

系统默认编译器仍是 `/usr/bin/g++-14`。本次普通入口的清单使用离线 GCC 14.2.0。
从已验证的 Ubuntu amd64 包中取得以下五个版本为
`14.2.0-4ubuntu2~24.04.2` 的文件。先依据发行版索引验证各包，
再在新的私有目录解包。不要安装到系统前缀。工具会在运行编译器前校验
1,123 项目录、文件和软链接，记录实际驱动摘要，并将路径规范化为
`$GCC14/usr/bin/x86_64-linux-gnu-g++-14`。

```bash
set -euo pipefail
umask 077
work=$(mktemp -d)
export TAOMNI_QA_CEF_GCC14_ROOT="$work/gcc14"
mkdir -m700 "$TAOMNI_QA_CEF_GCC14_ROOT"
for pkg in g++-14 g++-14-x86-64-linux-gnu gcc-14-x86-64-linux-gnu libgcc-14-dev libstdc++-14-dev
do
  dpkg-deb -x "$DEBS/${pkg}_14.2.0-4ubuntu2~24.04.2_amd64.deb" "$TAOMNI_QA_CEF_GCC14_ROOT"
done
chmod 700 "$TAOMNI_QA_CEF_GCC14_ROOT"
base="$PWD/qa-ui-auto-tests/native/browser-v2"
linux="$base/linux"
export PYTHONPATH="$linux"
python3 -B "$linux/build_candidate.py" "$CACHE" >"$work/first.log"
python3 -B "$linux/build_candidate.py" "$CACHE" >"$work/second.log"
cmp "$work/first.log" "$work/second.log"
python3 -B "$linux/notices/bom.py" "$CACHE" >"$work/inventory.cdx.json"
```

`CACHE` 为已按 `distribution.py` 核对并解包的私有目录，含 SDK 与清单。
只有 `signed_package.REVIEWED` 指定的完整候选可签名。宿主和客户端的间接
头文件也计入清单。本轮清单为
`89761770e67b21434dab4083ace1c2303416355bb432470ec93dfa1e1ef3ff13`，
含 234 个运行文件。客户端需要 glibc 2.38。对照安装的前一版本也使用同一编译环境。观察器同时校验 libglvnd 1.7.0-1build1 的
libEGL、libGL 两个实体文件，签名前必须与编译清单一致。

## 复现仅供安装的前一版本

替换测试要求两版工具链、系统库、ABI 和 SDK 完全相同。前一版的 C++ 入口固定在
`1153c092ab889e836fbe9ca02509128d2042684b`，只用于安装及回滚，不能启动。
在上面的环境中，取出该版本的源码并使用本轮的编译记录器。四个后加的头文件
在旧版中没有引用。旧版原始回执仍应使用对应提交回放。

```bash
rel=qa-ui-auto-tests/native/browser-v2/linux
old="$work/$rel"
git archive 1153c092ab889e836fbe9ca02509128d2042684b "$rel" | tar xf - -C "$work"
cp "$linux/qa_compiler.py" "$old/"
sed -e 's/, "service_guard.h", "service_filter.h"//' \
    -e 's/"supervised_child.h", "service_proc.h", //' \
    "$linux/build_candidate.py" >"$old/build_candidate.py"
python3 -B "$old/build_candidate.py" "$CACHE"
```

## 隔离运行

在 QA 构建的源码目录串行运行。使用有效的 `com.taomni.app.qa` Release 构建，
禁用无关的 RDP 探针。编译安装器和桌面控制器时，环境变量
`CARGO_BUILD_JOBS` 要与生成 Release 身份记录时一致。普通桌面分支支持原有
Rust 1.94，也核对本轮 Linux x64 上的 Rust 1.98.0 和 Cargo 1.98.0 精确版本、
二进制对应的 Cargo 指纹、所选三个归档的编译器指纹与各自的 SHA-256。
SDK 对照仍使用原工具链。

当系统没有 Weston 且 bwrap 不支持只读叠加挂载时，将
`BV2_QA_WESTON_USR` 指向已经核对的 Weston 13 及依赖的 usr 目录。
保持 `BV2_QA_USR` 未设置。只在独立显示服务进程中只读挂载前者。
CEF 和桌面程序继续使用各自的系统库。不要把宿主桌面的 X11 或 Wayland
授权文件作为输入。

```bash
report="$PWD/qa-ui-auto-report/_local"
mkdir -p "$report"
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false
export TMPDIR=/tmp
xvfb-run -a -s "-screen 0 1600x1000x24 -noreset -nolisten tcp -extension MIT-SHM" \
  python3 -B "$linux/probe.py" "$CACHE" "$report/cef-matrix" --matrix --x11 --loss --nested
```

即使普通启动被否决，也要保留该次回执。分别核对各阶段是否完成，
并独立运行桌面检查。每次复测使用新的输出目录。

```bash
bash "$base/owner/dual_display.sh" "$PWD" "$CACHE" "$report/cef-desktop" --display-only
```

只有在获得真实矩阵和桌面回执后，才按
[联合核对步骤](../../../../docs-feature/tao-browser-v2/cef-linux-signed-runs.md#linux-native-desktop)
构造 `TAOMNI_QA_CEF_LINUX`，用原有 TC-BV2-011 验证两个不同签名者、
完全一致的安装器和源码、六组普通启动、退出以及桌面重开。回执摘要只定位证据。
普通 CEF 控制使用其既有的图形策略，不能算作硬件首帧或硬件工作量。
