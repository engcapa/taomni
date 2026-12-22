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
} from "./settingsSearch";

const t = (key: string) => key;

describe("settingsSearch groups", () => {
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
    // "proxy" finds the app proxy, both browser proxy entries, Mobile Web
    // reverse-proxy domains and ACP proxy settings.
    const ids = matchingIds("proxy", t);
    expect(ids).toEqual(["app-proxy", "browser-network", "browser-local-html", "mobile-service", "ai-acp"]);
    expect(matchingGroupIds(ids)).toEqual(["network", "browser", "ai"]);
  });

  it("maps every Browser settings entry into the browser group in render order", () => {
    for (const id of ["browser-links", "browser-search", "browser-identities", "browser-network", "browser-data", "browser-downloads", "browser-local-html", "browser-about"]) {
      expect(groupIdForEntry(id)).toBe("browser");
    }
    const group = SETTINGS_GROUPS.find((candidate) => candidate.id === "browser");
    expect(group?.entryIds).toEqual(["browser-links", "browser-search", "browser-identities", "browser-network", "browser-data", "browser-downloads", "browser-local-html", "browser-about"]);
    expect(SETTINGS_GROUPS.map((candidate) => candidate.id)).toEqual([
      "general", "code", "database", "terminal", "security", "backup", "network", "browser", "ai",
    ]);
  });

  it("finds browser entries in English and Chinese", () => {
    expect(matchingIds("web links", t)).toContain("browser-links");
    expect(matchingIds("search engine", t)).toContain("browser-search");
    expect(matchingIds("local html", t)).toEqual(["browser-local-html"]);
    expect(matchingIds("网页链接打开方式", t)).toEqual(["browser-links"]);
    expect(matchingIds("搜索引擎", t)).toEqual(["browser-search"]);
    expect(matchingIds("浏览数据", t)).toEqual(["browser-data"]);
    expect(matchingIds("本地 HTML", t)).toEqual(["browser-local-html"]);
    expect(matchingIds("清空数据", t)).toEqual(["browser-data"]);
  });

  it.each([
    ["browserSettings.linkTargetTitle", "browser-links"],
    ["browserSettings.searchEngineTitle", "browser-search"],
    ["browserSettings.networkTitle", "browser-network"],
    ["browserSettings.dataTitle", "browser-data"],
    ["browserSettings.localHtmlTitle", "browser-local-html"],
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
