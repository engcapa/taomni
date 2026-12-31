# 内置在线浏览器移除说明（发行草稿）

> 适用于移除内置在线浏览器的首个发行版。发布前由维护者按[设计 §3.0](../tao-browser-v2-design.md#30-合入与发布规则dec-11dec-14)确认版本和时机。仅供审阅。

## 中文

此版本移除了内置在线浏览器。原浏览器中的身份、书签、历史记录和下载记录不会迁移。相关文件仍保留在原应用数据目录的 `browser/` 下，升级不会自动删除这些文件。

**您在会话列表中保存的 Browser 会话仍可打开。** 这些会话保存的是网页地址，与原浏览器内的书签分开存放。在「设置 → 常规 → 网页链接」中可以选择「打开前询问」或「系统浏览器」。如果以前选择的是内置浏览器，打开时会先询问。系统浏览器使用自己的网络设置和登录状态。

本地 HTML 预览仍可独立使用，无需安装浏览器模块。预览只读取获准的本地资源，阻止远程资源和网络连接。即使保存过文档脚本偏好，本版也不会运行文档脚本。打开预览中的网页链接前仍需单独确认。

## English

This release removes the built-in online browser. Its profiles, bookmarks, history and download records will not migrate. The files remain under `browser/` in the original application data directory. Upgrading leaves them in place.

**You can still open saved Browser sessions.** The sessions list stores website addresses separately from the old browser’s bookmarks. Under Settings → General → Web links, you can choose to be asked before opening links or use your system browser. If you previously chose the built-in browser, Taomni will ask first. Your system browser uses its own network settings and sign-in state.

Local HTML preview works independently without a browser module. It reads only approved local resources and blocks remote resources and network connections. Document scripts stay disabled in this release even if you saved a script preference. Opening a web link from a local preview still requires separate confirmation.
