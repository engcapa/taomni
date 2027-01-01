import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { defaultBrowserPreferences, type BrowserPreferences, type BrowserPreferencesWriteResult } from "./legacyHtmlPreferenceStore";

const mocks = vi.hoisted(() => ({
  read: vi.fn<() => Promise<BrowserPreferences>>(),
  write: vi.fn<(expected: number, preferences: BrowserPreferences) => Promise<BrowserPreferencesWriteResult>>(),
}));
vi.mock("./legacyHtmlPreferenceStore", async (original) => ({
  ...await original<typeof import("./legacyHtmlPreferenceStore")>(),
  browserPreferencesRead: mocks.read,
  browserPreferencesWrite: mocks.write,
}));

import {
  ensureLegacyHtmlPreferencesMigrated, LOCAL_HTML_MIGRATION_EVENT, LOCAL_HTML_MIGRATION_KEY,
  readLegacyHtmlMigrationNotice, readLegacyHtmlPreferences, resetLegacyHtmlMigrationForTests,
} from "./legacyHtmlPreferencesFixture";
import { FILE_OPEN_PREFERENCES_KEY } from "../lib/openFile/preferences";

const customProxy = {
  enabled: true, mode: "manual", session_id: "", kind: "http", host: "proxy.local", port: 8080,
  username: "u", password_ref: "vault:html-password",
};

function serverPreferences(overrides: Partial<BrowserPreferences> = {}): BrowserPreferences {
  return { ...defaultBrowserPreferences(), revision: 4, linkTarget: "system", ...overrides };
}
function legacyStored(fields: Record<string, unknown>): string {
  return JSON.stringify({ wrap: false, htmlScripts: true, htmlNetwork: "block", htmlProxyMode: "app", htmlCustomProxy: customProxy, ...fields });
}
function accepted(revision: number, preferences: BrowserPreferences): BrowserPreferencesWriteResult {
  return { accepted: true, conflict: false, revision, preferences: { ...preferences, revision } };
}

beforeEach(() => {
  localStorage.clear();
  vi.clearAllMocks();
  resetLegacyHtmlMigrationForTests();
  mocks.read.mockResolvedValue(serverPreferences());
  mocks.write.mockImplementation(async (expected, preferences) => accepted(expected + 1, preferences));
});
afterEach(() => { resetLegacyHtmlMigrationForTests(); });

describe("legacy local HTML preference migration", () => {
  it("migrates scripts, network policy and proxy into localHtml while preserving unrelated fields", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({
      htmlScripts: false, htmlNetwork: "ask", htmlProxyMode: "custom", htmlCustomProxy: customProxy,
    }));
    const events: unknown[] = [];
    const listener = (event: Event) => events.push((event as CustomEvent).detail);
    window.addEventListener(LOCAL_HTML_MIGRATION_EVENT, listener);
    try {
      const result = await ensureLegacyHtmlPreferencesMigrated();
      expect(result.status).toBe("migrated");
      expect(result.notice).toMatchObject({ status: "migrated", reasons: [], networkBlocked: false });
      expect(result.notice.migratedAt).toBeGreaterThan(0);
      expect(mocks.write).toHaveBeenCalledTimes(1);
      const [expectedRevision, written] = mocks.write.mock.calls[0];
      expect(expectedRevision).toBe(4);
      expect(written.linkTarget).toBe("system");
      expect(written.localHtml).toMatchObject({
        scripts: false,
        networkPolicy: "ask",
        network: { mode: "custom", custom: { ...customProxy, enabled: true } },
      });
      // Marker only after a committed write; the legacy key is retained for rollback.
      expect(JSON.parse(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)!)).toMatchObject({ version: 1, status: "migrated", revision: 5 });
      expect(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)).toContain("htmlScripts");
      expect(readLegacyHtmlMigrationNotice()).toMatchObject({ status: "migrated", reasons: [] });
      expect(events).toHaveLength(1);
      // Idempotent: a second call does not write again.
      expect((await ensureLegacyHtmlPreferencesMigrated()).status).toBe("already");
      expect(mocks.write).toHaveBeenCalledTimes(1);
    } finally { window.removeEventListener(LOCAL_HTML_MIGRATION_EVENT, listener); }
  });

  it("only migrates Vault references and drops plaintext credentials with a notice", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({
      htmlProxyMode: "custom", htmlCustomProxy: { ...customProxy, password_ref: "plaintext-secret" },
    }));
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.status).toBe("migrated");
    expect(result.notice).toMatchObject({ status: "partial", networkBlocked: true });
    expect(result.notice.reasons).toEqual(expect.arrayContaining(["proxy-password-ref-dropped"]));
    const written = mocks.write.mock.calls[0][1];
    expect(written.localHtml.network.custom.password_ref).toBe("");
    expect(JSON.stringify(written)).not.toContain("plaintext-secret");
    expect(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)).toContain("plaintext-secret");
  });

  it("falls back to safe defaults for a corrupt legacy payload and reports reasons", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, "{not-json");
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.status).toBe("migrated");
    expect(result.notice).toMatchObject({ status: "partial", reasons: ["legacy-corrupt"] });
    const written = mocks.write.mock.calls[0][1];
    expect(written.localHtml).toMatchObject({ scripts: true, networkPolicy: "block", network: { mode: "app" } });
  });

  it("sanitizes invalid field types individually instead of discarding valid legacy values", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({
      htmlScripts: "yes", htmlNetwork: "always", htmlProxyMode: "magic",
    }));
    const legacy = readLegacyHtmlPreferences();
    expect(legacy.fields).toMatchObject({ scripts: true, networkPolicy: "block", proxyMode: "app" });
    expect(legacy.reasons).toEqual(expect.arrayContaining(["scripts-invalid", "network-invalid", "proxy-mode-invalid"]));
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.notice.status).toBe("partial");
    const written = mocks.write.mock.calls[0][1];
    expect(written.localHtml).toMatchObject({ scripts: true, networkPolicy: "block", network: { mode: "app" } });
  });

  it("keeps an incomplete custom proxy selectable but marks networking blocked", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({
      htmlProxyMode: "custom", htmlCustomProxy: { ...customProxy, host: "", port: 0 },
    }));
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.notice).toMatchObject({ status: "partial", networkBlocked: true });
    expect(result.notice.reasons).toContain("proxy-incomplete");
    const written = mocks.write.mock.calls[0][1];
    expect(written.localHtml.network).toMatchObject({ mode: "custom", custom: { mode: "manual", host: "", port: 0 } });
  });

  it("does not carry one ordinary profile's legacy write across a changed profile at the same revision", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    mocks.read.mockResolvedValueOnce(serverPreferences({ regularOwner: "a" }))
      .mockResolvedValueOnce(serverPreferences({ regularOwner: "b" }));
    mocks.write.mockResolvedValueOnce({ accepted: false, conflict: true, revision: 4 });
    const r = await ensureLegacyHtmlPreferencesMigrated();
    expect(r.status).toBe("failed");
    expect(mocks.write).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).toBeNull();
  });

  it("records only the committed public ordinary owner and revision in the migration notice", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    mocks.read.mockResolvedValue(serverPreferences({ regularOwner: "ordinary" }));
    const r = await ensureLegacyHtmlPreferencesMigrated();
    expect(r.notice).toMatchObject({ status: "migrated", owner: "ordinary", revision: 5 });
    const marker = JSON.parse(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)!);
    expect(marker).toEqual({ version: 1, ...r.notice });
    expect(Object.keys(marker).sort()).toEqual(["migratedAt","networkBlocked","owner","reasons","revision","status","version"]);
    expect(mocks.write).toHaveBeenCalledTimes(1);
  });

  it("never imports or persists a historical marker in an explicitly non-regular context", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    mocks.read.mockResolvedValue(serverPreferences({ regularOwner: null }));
    const reads = vi.spyOn(Storage.prototype, "getItem");
    const r = await ensureLegacyHtmlPreferencesMigrated();
    try { expect(reads.mock.calls.some(([key]) => key === FILE_OPEN_PREFERENCES_KEY)).toBe(false); }
    finally { reads.mockRestore(); }
    expect(r.status).toBe("none");
    expect(mocks.write).not.toHaveBeenCalled();
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).toBeNull();
  });

  it("retries on a revision conflict and preserves concurrent edits to unrelated fields", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    let calls = 0;
    mocks.write.mockImplementation(async (expected, preferences) => {
      calls += 1;
      if (calls === 1) return { accepted: false, conflict: true, revision: 9, preferences: serverPreferences({ revision: 9 }) };
      return accepted(expected + 1, preferences);
    });
    mocks.read.mockResolvedValueOnce(serverPreferences({ revision: 4 }))
      .mockResolvedValueOnce(serverPreferences({ revision: 9, linkTarget: "internal", searchTemplate: "https://example.invalid/?q={query}" }));
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.status).toBe("migrated");
    expect(result.notice.reasons).toContain("conflict");
    expect(mocks.write).toHaveBeenCalledTimes(2);
    const [secondRevision, secondPreferences] = mocks.write.mock.calls[1];
    expect(secondRevision).toBe(9);
    expect(secondPreferences.linkTarget).toBe("internal");
    expect(secondPreferences.searchTemplate).toBe("https://example.invalid/?q={query}");
    expect(secondPreferences.localHtml.scripts).toBe(false);
  });

  it("does not mark the migration complete when every write fails, and stays retryable", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    mocks.write.mockRejectedValueOnce(new Error("POLICY_DENIED: storage unavailable"));
    const failed = await ensureLegacyHtmlPreferencesMigrated();
    expect(failed.status).toBe("failed");
    expect(failed.notice).toMatchObject({ status: "failed", reasons: expect.arrayContaining(["permission-denied"]) });
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).toBeNull();
    expect(readLegacyHtmlMigrationNotice().status).toBe("failed");
    mocks.write.mockImplementation(async (expected, preferences) => accepted(expected + 1, preferences));
    const retried = await ensureLegacyHtmlPreferencesMigrated();
    expect(retried.status).toBe("migrated");
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).not.toBeNull();
  });

  it("reports repeated conflicts without committing a marker", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({}));
    mocks.write.mockResolvedValue({ accepted: false, conflict: true, revision: 10 });
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.status).toBe("failed");
    expect(result.notice.reasons).toContain("conflict");
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).toBeNull();
  });

  it("is a no-op without legacy data and shares one transaction across concurrent callers", async () => {
    const absent = await ensureLegacyHtmlPreferencesMigrated();
    expect(absent.status).toBe("none");
    expect(mocks.write).not.toHaveBeenCalled();
    expect(JSON.parse(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)!)).toMatchObject({ status: "none" });

    resetLegacyHtmlMigrationForTests();
    localStorage.clear();
    mocks.write.mockClear();
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({ htmlScripts: false }));
    let release!: () => void;
    mocks.write.mockImplementationOnce((expected, preferences) => new Promise((resolve) => {
      release = () => resolve(accepted(expected + 1, preferences));
    }));
    const first = ensureLegacyHtmlPreferencesMigrated();
    const second = ensureLegacyHtmlPreferencesMigrated();
    await Promise.resolve();
    await Promise.resolve();
    expect(mocks.write).toHaveBeenCalledTimes(1);
    release();
    const [one, two] = await Promise.all([first, second]);
    expect(one.status).toBe("migrated");
    expect(two.status).toBe("migrated");
    expect(mocks.write).toHaveBeenCalledTimes(1);
  });

  it("reports a failed read without writing the marker", async () => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, legacyStored({}));
    mocks.read.mockRejectedValueOnce(new Error("UNAVAILABLE"));
    const result = await ensureLegacyHtmlPreferencesMigrated();
    expect(result.status).toBe("failed");
    expect(result.notice.reasons).toContain("read-failed");
    expect(localStorage.getItem(LOCAL_HTML_MIGRATION_KEY)).toBeNull();
  });
});
