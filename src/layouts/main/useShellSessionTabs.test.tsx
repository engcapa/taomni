import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { openWebLink, type OpenWebLinkResult } from "../../lib/browser/openWebLink";
import { t } from "../../lib/i18n";
import type { SessionConfig } from "../../lib/ipc";
import { useShellSessionTabs } from "./useShellSessionTabs";

vi.mock("../../lib/browser/openWebLink", () => ({ openWebLink: vi.fn() }));

const bookmark: SessionConfig = {
  id: "original", name: "Docs", session_type: "Browser", host: "///docs.example.test", port: 8443,
  username: null, auth_method: "None", options_json: "{}", group_path: "Work",
  sort_order: 1, created_at: 1, updated_at: 1, last_connected_at: null,
};
const success = { ok: true, target: "system", requestId: "first" } as const;

function setup() {
  const markConnected = vi.fn(async (_id: string) => {});
  const setStatusMessage = vi.fn();
  const { result } = renderHook(() => useShellSessionTabs({
    markConnected, setStatusMessage, addTab: vi.fn(),
  }));
  return { open: result.current.openBrowserSession, markConnected, setStatusMessage };
}

describe("saved Browser session handoff", () => {
  beforeEach(() => { vi.mocked(openWebLink).mockReset(); });

  it("waits for dispatch and records only the original bookmark", async () => {
    let confirm!: (result: OpenWebLinkResult) => void;
    vi.mocked(openWebLink).mockReturnValue(new Promise((resolve) => { confirm = resolve; }));
    const { open, markConnected } = setup();
    const current = { ...bookmark };
    open(current);
    expect(openWebLink).toHaveBeenCalledWith({
      href: "https://docs.example.test:8443", source: "legacy-browser-session",
    });
    expect(markConnected).not.toHaveBeenCalled();
    current.id = "replacement";
    confirm(success);
    await waitFor(() => expect(markConnected).toHaveBeenCalledWith("original"));
    expect(markConnected).toHaveBeenCalledTimes(1);
  });

  it.each(["source-changed", "invalid-url", "system-failed"] as const)(
    "keeps recents unchanged after %s and permits an explicit retry",
    async (code) => {
      vi.mocked(openWebLink)
        .mockResolvedValueOnce({ ok: false, error: "Declined", code, retryable: false })
        .mockResolvedValueOnce(success);
      const { open, markConnected, setStatusMessage } = setup();
      open(bookmark);
      await waitFor(() => expect(setStatusMessage).toHaveBeenCalledWith("Declined"));
      expect(markConnected).not.toHaveBeenCalled();
      open(bookmark);
      await waitFor(() => expect(markConnected).toHaveBeenCalledTimes(1));
    },
  );

  it("does not replay a shared dispatch receipt", async () => {
    vi.mocked(openWebLink).mockResolvedValueOnce(success)
      .mockResolvedValueOnce({ ...success, deduplicated: true });
    const { open, markConnected } = setup();
    open(bookmark);
    open(bookmark);
    await waitFor(() => expect(markConnected).toHaveBeenCalledTimes(1));
  });

  it("preserves full URLs and never adds the configured port to them", async () => {
    vi.mocked(openWebLink).mockResolvedValue(success);
    const { open, markConnected } = setup();
    const href = "HTTP://docs.example.test:9090/a?x=123#title";
    open({ ...bookmark, host: " " + href + " " });
    expect(openWebLink).toHaveBeenCalledWith({ href, source: "legacy-browser-session" });
    await waitFor(() => expect(markConnected).toHaveBeenCalledWith(bookmark.id));
  });

  it("keeps unexpected provider errors private", async () => {
    vi.mocked(openWebLink).mockRejectedValue(new Error("private query"));
    const { open, markConnected, setStatusMessage } = setup();
    open(bookmark);
    await waitFor(() => expect(setStatusMessage).toHaveBeenCalledWith(t("links.openFailed")));
    expect(markConnected).not.toHaveBeenCalled();
  });

  it("separates a recent-session write failure from a successful handoff", async () => {
    vi.mocked(openWebLink).mockResolvedValue(success);
    const { open, markConnected, setStatusMessage } = setup();
    markConnected.mockRejectedValue(new Error("private path"));
    open(bookmark);
    await waitFor(() => expect(setStatusMessage).toHaveBeenCalledWith(t("links.recentUpdateFailed")));
    expect(openWebLink).toHaveBeenCalledTimes(1);
    expect(markConnected).toHaveBeenCalledTimes(1);
  });

  it("reports an empty host without marking or dispatching", () => {
    const { open, markConnected, setStatusMessage } = setup();
    open({ ...bookmark, host: " " });
    expect(setStatusMessage).toHaveBeenCalledWith(t("status.browserSessionMissing"));
    expect(openWebLink).not.toHaveBeenCalled();
    expect(markConnected).not.toHaveBeenCalled();
  });
});
