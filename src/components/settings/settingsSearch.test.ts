import { afterEach, describe, expect, it } from "vitest";
import { setLocale, t as translate } from "../../lib/i18n";
afterEach(() => setLocale("en"));
import {
  ENTRY_TO_GROUP,
  SETTINGS_GROUPS,
  SETTINGS_SEARCH_ENTRIES,
  groupIdForEntry,
  matchingGroupIds,
  matchingIds,
  resolveSettingsSection,
} from "./settingsSearch";
import { buildSettingsEntryIndex, isRetiredBrowserSearch, isRetiredBrowserSection, resolveSettingsAnchor } from "./settingsCatalog";

const t = (key: string) => key;

describe("settingsSearch groups", () => {

  it("validates exact ownership in a selectable catalog rather than silently overwriting groups", () => {
    const entries = [{ id: "web-links", titleKeys: [], terms: [] }];
    const group = { id: "general", titleKey: "general", entryIds: ["web-links"] };
    expect(buildSettingsEntryIndex(entries, [group]).get("web-links")).toBe("general");
    expect(() => buildSettingsEntryIndex([...entries, ...entries], [group])).toThrow("Duplicate settings entry");
    expect(() => buildSettingsEntryIndex(entries, [group, group])).toThrow("Duplicate settings group");
    expect(() => buildSettingsEntryIndex(entries, [group, { ...group, id: "browser" }])).toThrow("Multiple settings owners");
    expect(() => buildSettingsEntryIndex(entries, [{ ...group, entryIds: ["unknown"] }])).toThrow("Unknown settings entry");
    expect(() => buildSettingsEntryIndex(entries, [])).toThrow("Missing settings owner");
  });

  it("keeps live legacy anchors and relocates only to active Core controls", () => {
    expect(resolveSettingsSection("browser-links")).toBe("web-links");
    expect(resolveSettingsSection("browser-local-html")).toBe("file-open-local-html");
    expect(groupIdForEntry("file-open-local-html")).toBe("general");
    expect(groupIdForEntry("browser-local-html")).toBeUndefined();
    expect(resolveSettingsSection("web-links")).toBe("web-links");
    expect(groupIdForEntry("web-links")).toBe("general");
    const core = new Map([["web-links", "general"], ["file-open-local-html", "general"]]);
    expect(resolveSettingsAnchor(core, "browser-links")).toBe("web-links");
    expect(resolveSettingsAnchor(core, "browser-local-html")).toBe("file-open-local-html");
    expect(resolveSettingsAnchor(core, "browser-network")).toBeUndefined();
    expect(resolveSettingsAnchor(core, "browser-search")).toBeUndefined();
    expect(resolveSettingsAnchor(new Map([["file-open", "general"]]), "browser-local-html")).toBeUndefined();
  });

  it("maps every search entry to exactly one group", () => {
    const entryIds = SETTINGS_SEARCH_ENTRIES.map((e) => e.id);
    const grouped = SETTINGS_GROUPS.flatMap((g) => g.entryIds);
    expect(new Set(grouped).size).toBe(grouped.length);
    expect(grouped.sort()).toEqual([...entryIds].sort());
    for (const id of entryIds) {
      expect(groupIdForEntry(id)).toBeTruthy();
      expect(ENTRY_TO_GROUP.get(id)).toBe(groupIdForEntry(id));
    }
  });

  it("returns ordered unique group ids for multi-group matches", () => {
    // Local HTML is offline. The module download proxy and the application
    // proxy remain independently searchable.
    const ids = matchingIds("proxy", t);
    expect(ids).toEqual(["module-store", "app-proxy", "mobile-service", "ai-acp"]);
    expect(matchingGroupIds(ids)).toEqual(["general", "network", "ai"]);
  });

  it("exposes no inactive online settings and keeps the two independent Core owners", () => {
    for (const id of ["browser", "browser-search", "browser-identities", "browser-network",
      "browser-data", "browser-downloads", "browser-about"]) {
      expect(isRetiredBrowserSection(id)).toBe(true);
      expect(resolveSettingsSection(id)).toBeUndefined();
      expect(groupIdForEntry(id)).toBeUndefined();
    }
    for (const id of ["browser-links", "browser-local-html", "unknown-browser", "app-proxy", "module-store"]) {
      expect(isRetiredBrowserSection(id)).toBe(false);
    }
    expect(SETTINGS_GROUPS.map(group => group.id)).toEqual([
      "general", "code", "database", "terminal", "security", "backup", "central-storage", "network", "ai",
    ]);
    for (const query of ["browser proxy", "浏览器代理", "identity rules", "浏览器身份", "浏览数据", "webrtc"]) {
      expect(isRetiredBrowserSearch(query)).toBe(true);
      expect(matchingIds(query, t)).toEqual([]);
    }
    for (const query of ["proxy", "代理", "browser", "local html", "模块下载代理", "网页链接"]) {
      expect(isRetiredBrowserSearch(query)).toBe(false);
    }
    const future = new Map([["browser-network", "browser"], ["app-proxy", "network"]]);
    expect(resolveSettingsAnchor(future, "browser-network")).toBe("browser-network");
  });

  it("finds only active Core entries in English and Chinese", () => {
    for (const term of ["central storage", "Feishu", "集中存储", "版本历史", "普通文件", "便签", "MFA", "恢复码", "同步"]) {
      expect(matchingIds(term, t)).toContain("central-storage");
    }
    expect(matchingIds("web links", t)).toContain("web-links");
    expect(matchingIds("search engine", t)).toEqual([]);
    expect(matchingIds("local html", t)).toEqual(["file-open-local-html"]);
    expect(matchingIds("网页链接打开方式", t)).toEqual(["web-links"]);
    expect(matchingIds("搜索引擎", t)).toEqual([]);
    expect(matchingIds("浏览数据", t)).toEqual([]);
    expect(matchingIds("本地 HTML", t)).toEqual(["file-open-local-html"]);
    for (const term of ["offline document", "scripts", "离线文档", "脚本"]) {
      expect(matchingIds(term, t)).toContain("file-open-local-html");
    }
    for (const term of ["module download proxy", "模块下载代理"]) {
      expect(matchingIds(term, t)).toEqual(["module-store"]);
    }
    for (const term of ["application proxy", "app proxy", "应用代理", "全局代理"]) {
      expect(matchingIds(term, t)).toEqual(["app-proxy"]);
    }
    expect(matchingIds("local HTML proxy", t)).toEqual([]);
    expect(matchingIds("清空数据", t)).toEqual([]);
  });

  it.each([
    ["webLinks.heading", "web-links"],
    ["webLinks.ask", "web-links"],
    ["webLinks.system", "web-links"],
    ["settings.appProxyTitle", "app-proxy"],
    ["settings.moduleStoreTitle", "module-store"],
    ["coreDocuments.heading", "file-open-local-html"],
    ["coreDocuments.scripts", "file-open-local-html"],
  ] as const)("finds %s through its localized visible title in en and zh-CN", (key, entryId) => {
    for (const locale of ["en", "zh-CN"] as const) {
      setLocale(locale);
      expect(matchingIds(translate(key), translate)).toContain(entryId);
    }
  });

  it("matches the sftp double-click settings entry under the terminal group", () => {
    // terms match via term.includes(query); identity `t` skips titleKeys.
    const ids = matchingIds("double click", t);
    expect(ids).toEqual(["sftp"]);
    expect(groupIdForEntry("sftp")).toBe("terminal");
  });

  it("matches Kotlin toolchain settings under the code group", () => {
    const ids = matchingIds("kotlin", t);
    expect(ids).toEqual(["sdks"]);
    expect(groupIdForEntry("sdks")).toBe("code");
  });

  it("finds the module store in both English and Chinese search terms", () => {
    expect(matchingIds("plugin", t)).toContain("module-store");
    expect(matchingIds("模块商店", t)).toContain("module-store");
    expect(groupIdForEntry("module-store")).toBe("general");
  });

  it.each(["en", "zh-CN"] as const)("finds mobile settings through localized visible titles in %s", locale => {
    setLocale(locale);
    for (const key of ["mobileSettings.title", "mobileSettings.allowOpenSessions", "mobileSettings.allowScreenCapture", "mobileSettings.hostsTitle", "mobileSettings.allowAllHosts", "feishuSettings.title"]) {
      expect(matchingIds(translate(key), translate)).toContain("mobile-service");
    }
    expect(groupIdForEntry("mobile-service")).toBe("network");
  });

  it("preserves group order even when entry list is reordered", () => {
    expect(matchingGroupIds(["ai-acp", "app-proxy", "language"])).toEqual([
      "ai",
      "network",
      "general",
    ]);
  });
});
