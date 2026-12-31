import { renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { openWebLink, type OpenWebLinkResult } from "../../lib/webLinks/openWebLink";
import { t } from "../../lib/i18n";
import type { SessionConfig } from "../../lib/ipc";
import { useShellSessionTabs } from "./useShellSessionTabs";
import { useSessionStore } from "../../stores/sessionStore";

vi.mock("../../lib/webLinks/openWebLink", () => ({ openWebLink: vi.fn() }));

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
  beforeEach(() => {
    vi.mocked(openWebLink).mockReset();
    useSessionStore.setState({ sessions: [bookmark] });
  });
  afterEach(() => { useSessionStore.setState({ sessions: [] }); });

  it("waits for dispatch and records only the original bookmark", async () => {
    let confirm!: (result: OpenWebLinkResult) => void;
    vi.mocked(openWebLink).mockReturnValue(new Promise((resolve) => { confirm = resolve; }));
    const { open, markConnected } = setup();
    const current = { ...bookmark };
    open(current);
    expect(openWebLink).toHaveBeenCalledWith({
      href: "https://docs.example.test:8443", source: "legacy-browser-session", isValid: expect.any(Function),
    });
    expect(markConnected).not.toHaveBeenCalled();
    current.id = "replacement";
    current.host = "replacement.test";
    confirm(success);
    await waitFor(() => expect(markConnected).toHaveBeenCalledWith("original", {
      host: bookmark.host, port: bookmark.port, created_at: bookmark.created_at,
    }));
    expect(markConnected).toHaveBeenCalledTimes(1);
  });

  it.each(["cancel", "manage", "copy"] as const)("keeps recents unchanged on %s", async (handled) => {
    vi.mocked(openWebLink).mockResolvedValue({ ok: true, handled, requestId: "decision" });
    const { open, markConnected, setStatusMessage } = setup();
    open(bookmark);
    await Promise.resolve();
    expect(openWebLink).toHaveBeenCalledTimes(1);
    expect(markConnected).not.toHaveBeenCalled();
    expect(setStatusMessage).not.toHaveBeenCalled();
  });

  it.each([[], [{ ...bookmark, host: "new.test" }], [{ ...bookmark, created_at: 99 }]].map(sessions => ({ sessions })))(
    "invalidates edits, replacements and removals during review ($sessions)", async ({ sessions }) => {
      let finish!: (value: OpenWebLinkResult) => void;
      vi.mocked(openWebLink).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
      const { open, markConnected } = setup();
      open(bookmark);
      const [request] = vi.mocked(openWebLink).mock.calls[0];
      expect(request.isValid?.()).toBe(true);
      useSessionStore.setState({ sessions });
      expect(request.isValid?.()).toBe(false);
      finish(success);
      await Promise.resolve();
      expect(markConnected).not.toHaveBeenCalled();
      open(bookmark);
      expect(openWebLink).toHaveBeenCalledTimes(1);
    },
  );

  it("requires an explicit Quick Connect entry point for transient sessions", async () => {
    vi.mocked(openWebLink).mockResolvedValueOnce(success);
    const { open, markConnected } = setup();
    const quick = { ...bookmark, id: "quick-browser-123" };
    open(quick);
    expect(openWebLink).not.toHaveBeenCalled();
    open(quick, true);
    await Promise.resolve();
    expect(openWebLink).toHaveBeenCalledTimes(1);
    expect(markConnected).not.toHaveBeenCalled();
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
    const full = { ...bookmark, host: " " + href + " " };
    useSessionStore.setState({ sessions: [full] });
    open(full);
    expect(openWebLink).toHaveBeenCalledWith({ href, source: "legacy-browser-session", isValid: expect.any(Function) });
    await waitFor(() => expect(markConnected).toHaveBeenCalledWith(bookmark.id, {
      host: full.host, port: full.port, created_at: full.created_at,
    }));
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
