import type { SettingsSearchEntry } from "./settingsCatalog";

// Compatibility catalog while the old Browser UI remains mounted. Keep its
// search terms, IDs, and order identical until the independent Core controls
// actually take ownership of links and local HTML.
export const LEGACY_BROWSER_SETTINGS_ENTRIES: SettingsSearchEntry[] = [
  {
    id: "browser-links",
    titleKeys: ["browserSettings.linkTargetTitle"],
    terms: [
      "browser", "web links", "link target", "link opening", "default browser", "system browser", "built-in browser",
      "网站链接", "网页链接打开方式", "链接", "默认浏览器", "系统浏览器", "内置浏览器",
    ],
  },
  {
    id: "browser-search",
    titleKeys: ["browserSettings.searchEngineTitle"],
    terms: [
      "search engine", "bing", "google", "duckduckgo", "custom search", "search template",
      "搜索引擎", "搜索", "搜索模板", "自定义搜索",
    ],
  },
  {id:"browser-identities",titleKeys:["browserSettings.security.identities"],terms:["identity","identity rules","domain rules","startup","身份","路由规则","域名规则","恢复启动"]},
  {
    id: "browser-network",
    titleKeys: ["browserSettings.networkTitle"],
    terms: [
      "proxy", "socks", "socks5", "network", "outbound", "browser proxy", "direct connection",
      "浏览器代理", "代理", "网络", "直连", "出站",
    ],
  },
  {
    id: "browser-data",
    titleKeys: ["browserSettings.dataTitle"],
    terms: [
      "browsing data", "history", "clear history", "site data", "cache", "cookies", "download records", "restore list",
      "浏览数据", "历史", "清空数据", "清除历史", "网站数据", "缓存", "下载记录", "恢复列表",
    ],
  },
  {id:"browser-downloads",titleKeys:["browserSettings.security.downloads"],terms:["show completed downloads","finished downloads","已完成下载","下载记录"]},
  {
    id: "browser-local-html",
    titleKeys: ["browserSettings.localHtmlTitle"],
    terms: [
      "local html", "html", "sandbox", "scripts", "local file", "html proxy", "migration",
      "本地 HTML", "本地文件", "沙盒", "脚本", "代理", "迁移",
    ],
  },
  {id:"browser-about",titleKeys:["browserSettings.security.about"],terms:["browser engine","process sandbox","tracking prevention","third-party cookies","webrtc","safe browsing","file chooser","autoplay","DNS","WebSocket","site process isolation","network coverage","跨站进程","网络覆盖","域名解析","native page controls","fullscreen","script dialogs","link destination","drag and drop","站点认证","自动播放","全屏","脚本对话框","文件选择","拖入文件","链接目标","浏览器引擎","网页沙箱","浏览保护","跟踪防护","第三方 Cookie","引擎版本"]},
];

export const LEGACY_BROWSER_SETTINGS_ENTRY_IDS = LEGACY_BROWSER_SETTINGS_ENTRIES.map(({ id }) => id);
