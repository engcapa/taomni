import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  browserQa, freshState, loadState, resetBrowserStubForTests, saveState, STUB_STATE_KEY,
} from "../../stubs/commands/browserStubState";
import { webLinkStub } from "../../stubs/webLinkStub";
import { AppDialogProvider, confirmAppDialog, webLinkAppDialog } from "../appDialogs";
import { openWebLink, resetWebLinkState, type OpenWebLinkResult } from "../browser/openWebLink";
import { clearPendingSettingsSection, consumePendingSettingsSection } from "../settingsNavigation";
import { decideWebLink, prepareWebLink, readWebLinkPreference, saveWebLinkPreference } from "./client";
import { registerLinkWindow } from "./window";
import { QuickConnect } from "../../components/quickconnect/QuickConnect";
import { parseQuickConnectInput } from "../quickConnect";
import { openBrowserBookmark } from "./savedSession";

const core = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/core")>(),
  invoke: core,
}));
vi.mock("@tauri-apps/api/event", () => import("../../stubs/tauri-event"));

const KEY = "taomni.core.webLinks.v1";
const href = "https://example.test/path?doc=A%20B#item";
const link = { href, source: "markdown" };
const receiver = browserQa.externalOpens;
const copy = vi.fn();

function show() {
  const view = render(<AppDialogProvider><button>Original trigger</button></AppDialogProvider>);
  const trigger = screen.getByText("Original trigger");
  trigger.focus();
  return { ...view, trigger };
}

function queue(extra: Partial<Parameters<typeof openWebLink>[0]> = {}) {
  let result!: Promise<OpenWebLinkResult>;
  act(() => { result = openWebLink({ ...link, ...extra }); });
  return result;
}

beforeEach(() => {
  resetWebLinkState();
  clearPendingSettingsSection();
  receiver.length = 0;
  localStorage.removeItem(KEY);
  localStorage.removeItem(STUB_STATE_KEY);
  copy.mockReset().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText: copy }, configurable: true });
  core.mockReset().mockImplementation(async (name: string, args: { request: unknown }) => {
    if (name !== "core_web_link") throw new Error("Unexpected command");
    return webLinkStub(args.request);
  });
});
afterEach(() => {
  cleanup();
  resetWebLinkState();
  clearPendingSettingsSection();
  vi.useRealTimers();
  vi.restoreAllMocks();
  localStorage.removeItem(KEY);
  localStorage.removeItem(STUB_STATE_KEY);
});

describe("Core web link decisions", () => {
  it("retains legacy fixtures through the old renderer's own load and save lifecycle", async () => {
    try {
      resetBrowserStubForTests();
      localStorage.setItem(STUB_STATE_KEY, JSON.stringify({ preferences: { linkTarget: "system" } }));
      // The old settings service discards an incomplete history projection.
      expect(loadState().preferences.linkTarget).toBe("internal");
      for (const target of ["system", "internal", "unknown"] as const) {
        const snapshot = freshState({});
        const preferences = { ...snapshot.preferences, linkTarget: target, revision: 1 };
        localStorage.setItem(STUB_STATE_KEY, JSON.stringify({ ...snapshot, revision: 1, preferences }));
        saveState(loadState());
        expect(await readWebLinkPreference()).toMatchObject({
          target: target === "system" ? "system" : "ask", warning: target === "unknown",
        });
      }
    } finally {
      resetBrowserStubForTests();
    }
  });

  it.each([undefined, "internal", "unknown"])("asks for %s and never repairs the old record on cancel", async old => {
    const legacy = JSON.stringify({ preferences: { linkTarget: old }, untouched: 1 });
    localStorage.setItem(STUB_STATE_KEY, legacy);
    const { trigger } = show();
    const result = queue();
    const dialog = await screen.findByTestId("web-link-dialog");
    expect(dialog).toHaveAccessibleName("Open web link");
    expect(screen.getByTestId("web-link-dialog-url")).toHaveTextContent(href);
    if (old === "unknown") expect(dialog).toHaveTextContent("could not be verified");
    const cancel = screen.getByTestId("web-link-dialog-cancel");
    const confirm = screen.getByTestId("web-link-dialog-confirm");
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true });
    expect(confirm).toHaveFocus();
    fireEvent.keyDown(confirm, { key: "Tab" });
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(cancel, { key: "Escape", isComposing: true });
    expect(dialog).toBeVisible();
    fireEvent.keyDown(cancel, { key: "Escape" });
    expect(await result).toMatchObject({ handled: "cancel" });
    expect(trigger).toHaveFocus();
    expect(localStorage.getItem(STUB_STATE_KEY)).toBe(legacy);
    expect(localStorage.getItem(KEY)).toBeNull();
    expect(receiver).toEqual([]);
    expect(copy).not.toHaveBeenCalled();
  });

  it("sends one receiver request after approval, including a repeated activation", async () => {
    show();
    const first = queue({ requestId: "dupe" });
    const second = queue({ requestId: "dupe" });
    const confirm = await screen.findByTestId("web-link-dialog-confirm");
    expect(receiver).toEqual([]);
    fireEvent.click(confirm);
    expect(await first).toMatchObject({ ok: true, target: "system" });
    expect(await second).toMatchObject({ ok: true, target: "system", deduplicated: true });
    expect(receiver).toEqual([href]);
    expect(core).toHaveBeenCalledTimes(2);
    expect(core.mock.calls[1][1].request).toEqual({ op: "decide", action: "system", token: expect.any(String) });
  });

  it("consumes one completed Quick Connect Enter before the modal takes focus", async () => {
    const href = "https://example.test/copy?part=1#two";
    localStorage.setItem(KEY, JSON.stringify({ target: "ask", revision: 6 }));
    const markConnected = vi.fn();
    const submit = vi.fn((text: string) => {
      const { config, transient } = parseQuickConnectInput(text);
      void openBrowserBookmark(config, {
        source: "legacy-browser-session", openWebLink, transient, markConnected,
        lookup: () => undefined, setStatusMessage: vi.fn(),
      });
    });
    render(<AppDialogProvider><QuickConnect onConnectInput={submit} onConnectSession={vi.fn()} /></AppDialogProvider>);
    const field = screen.getByTestId("qc-input");
    field.focus();
    fireEvent.change(field, { target: { value: href } });
    fireEvent.keyDown(field, { key: "Enter", isComposing: true });
    fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
    fireEvent.keyDown(field, { key: "Enter", repeat: true });
    expect(submit).not.toHaveBeenCalled();
    expect(field).toHaveValue(href);
    expect(fireEvent.keyDown(field, { key: "Enter" })).toBe(false);
    expect(submit).toHaveBeenCalledExactlyOnceWith(href);
    expect(await screen.findByTestId("web-link-dialog-url")).toHaveTextContent(href);
    expect(screen.getByTestId("web-link-dialog-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("web-link-dialog-copy"));
    await waitFor(() => expect(copy).toHaveBeenCalledExactlyOnceWith(href));
    expect(markConnected).not.toHaveBeenCalled();
    expect(receiver).toEqual([]);
  });

  it("copies only the frozen URL, without an open or preference change", async () => {
    show();
    const result = queue();
    fireEvent.click(await screen.findByTestId("web-link-dialog-copy"));
    expect(await result).toMatchObject({ ok: true, handled: "copy" });
    expect(copy).toHaveBeenCalledExactlyOnceWith(href);
    expect(localStorage.getItem(KEY)).toBeNull();
    expect(receiver).toEqual([]);
  });

  it("keeps an existing system default and requires a new decision for one-shot internal", async () => {
    localStorage.setItem(STUB_STATE_KEY, JSON.stringify({ preferences: { linkTarget: "system" } }));
    show();
    expect(await openWebLink(link)).toMatchObject({ target: "system" });
    expect(receiver).toEqual([href]);
    const override = queue({ target: "internal" });
    expect(await screen.findByTestId("web-link-dialog-unavailable")).toHaveTextContent("unavailable");
    expect(receiver).toEqual([href]);
    fireEvent.click(screen.getByTestId("web-link-dialog-cancel"));
    expect(await override).toMatchObject({ handled: "cancel" });
    expect(await readWebLinkPreference()).toMatchObject({ target: "system" });
    expect(localStorage.getItem(KEY)).toBeNull();
    expect(receiver).toEqual([href]);
  });

  it("preserves a stored plugin selection and navigates to module management only on request", async () => {
    const saved = JSON.stringify({ target: "plugin", revision: 9 });
    localStorage.setItem(KEY, saved);
    show();
    const pending = queue();
    const manage = await screen.findByTestId("web-link-dialog-manage");
    expect(consumePendingSettingsSection()).toBeNull();
    fireEvent.click(manage);
    expect(await pending).toMatchObject({ handled: "manage" });
    expect(consumePendingSettingsSection()?.id).toBe("module-store");
    expect(localStorage.getItem(KEY)).toBe(saved);
    expect(receiver).toEqual([]);
  });

  it("cancels an open prompt when a committed preference changes and uses it only on the next action", async () => {
    show();
    const pending = queue();
    await screen.findByTestId("web-link-dialog");
    const snapshot = await readWebLinkPreference();
    await act(async () => { await saveWebLinkPreference(snapshot.revision, "system"); });
    expect(await pending).toMatchObject({ handled: "cancel" });
    expect(screen.queryByTestId("web-link-dialog")).toBeNull();
    expect(receiver).toEqual([]);
    expect(await saveWebLinkPreference(snapshot.revision, "ask")).toMatchObject({
      accepted: false, preference: { target: "system", revision: "choice:1" },
    });
    expect(await openWebLink(link)).toMatchObject({ target: "system" });
    expect(receiver).toEqual([href]);
  });

  it("requires a decision on corrupt storage, keeps the bad source and denies unavailable writes", async () => {
    localStorage.setItem(KEY, "broken");
    show();
    const pending = queue();
    expect(await screen.findByTestId("web-link-dialog")).toHaveTextContent("could not be verified");
    fireEvent.click(screen.getByTestId("web-link-dialog-cancel"));
    expect(await pending).toMatchObject({ handled: "cancel" });
    await expect(saveWebLinkPreference("unavailable", "system")).rejects.toThrow();
    expect(localStorage.getItem(KEY)).toBe("broken");
    expect(receiver).toEqual([]);
  });

  it("does not transfer a request to a new shell or leave queued decisions behind", async () => {
    expect(await openWebLink(link)).toMatchObject({ handled: "cancel" });
    const { unmount } = show();
    const first = queue({ requestId: "first" });
    await screen.findByTestId("web-link-dialog");
    const controller = new AbortController();
    const second = queue({ requestId: "second", signal: controller.signal });
    await waitFor(() => expect(core.mock.calls.filter(([, args]) => args.request.op === "prepare")).toHaveLength(3));
    act(() => controller.abort());
    expect(await second).toMatchObject({ ok: true, handled: "cancel" });
    unmount();
    expect(await first).toMatchObject({ handled: "cancel" });
    show();
    expect(screen.queryByTestId("web-link-dialog")).toBeNull();
    expect(receiver).toEqual([]);
  });

  it("expires queued offers while a different main-window confirmation owns focus", async () => {
    vi.useFakeTimers();
    show();
    let main!: Promise<boolean>;
    let pending!: ReturnType<typeof webLinkAppDialog>;
    act(() => {
      main = confirmAppDialog({ message: "Keep this open?" });
      pending = webLinkAppDialog({
        href, warning: false, pluginUnavailable: false, origin: document,
        signal: new AbortController().signal, expires: Date.now() + 120,
      });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(120); });
    expect(await pending).toBe("cancel");
    expect(screen.queryByTestId("web-link-dialog")).toBeNull();
    fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
    expect(await main).toBe(false);
    expect(screen.queryByTestId("web-link-dialog")).toBeNull();
  });

  it("isolates focus, Escape and owner disposal between a main and a detached document", async () => {
    show();
    const iframe = document.createElement("iframe");
    document.body.append(iframe);
    const child = iframe.contentWindow!;
    const doc = child.document;
    const opener = doc.createElement("button");
    doc.body.append(opener);
    const stop = registerLinkWindow(child, doc.body);
    try {
      let main!: Promise<boolean>;
      act(() => { main = confirmAppDialog({ message: "Main prompt" }); });
      vi.spyOn(doc, "hasFocus").mockReturnValue(true);
      opener.focus();
      const first = queue({ requestId: "child-a" });
      const childView = within(doc.body);
      const cancel = await childView.findByTestId("web-link-dialog-cancel");
      expect(cancel).toHaveFocus();
      expect(screen.queryByTestId("web-link-dialog")).toBeNull();
      expect(screen.getByTestId("confirm-dialog")).toBeInTheDocument();
      fireEvent.keyDown(cancel, { key: "Escape", keyCode: 229 });
      expect(cancel).toHaveFocus();
      fireEvent.keyDown(cancel, { key: "Escape" });
      expect(await first).toMatchObject({ handled: "cancel" });
      expect(opener).toHaveFocus();
      const second = queue({ requestId: "child-b" });
      await childView.findByTestId("web-link-dialog");
      act(() => stop());
      expect(await second).toMatchObject({ handled: "cancel" });
      expect(childView.queryByTestId("web-link-dialog")).toBeNull();
      fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
      expect(await main).toBe(false);
      expect(receiver).toEqual([]);
    } finally {
      stop();
      iframe.remove();
    }
  });

  it("rejects replay, forged module identity, implicit offline opening and stale offers", async () => {
    const input = { ...link, requestId: "once", target: "default" as const };
    await expect(prepareWebLink({ ...input, source: "browser-local" })).rejects.toThrow("LINK_DENIED");
    await expect(prepareWebLink({ ...input, source: "mail", moduleId: "taomni-plugin-mail" })).rejects.toThrow("LINK_DENIED");
    const offer = await prepareWebLink(input);
    await expect(prepareWebLink(input)).rejects.toThrow("LINK_STALE");
    localStorage.setItem(KEY, JSON.stringify({ target: "system", revision: 1 }));
    await expect(decideWebLink(offer.token, "system")).rejects.toThrow("LINK_STALE");
    await expect(decideWebLink(offer.token, "system")).rejects.toThrow("LINK_STALE");
    expect(receiver).toEqual([]);
  });
});
