import { StrictMode } from "react";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { writeDetachedHandoff } from "../../lib/detachedSession";
import type { VncDetachClaim } from "../../lib/vnc";
import { DEFAULT_VNC_VIEWER_OPTIONS, serializeVncViewerOptions } from "../../lib/vncOptions";
import DetachedSessionWindow, { type DetachedVncParams } from "./DetachedSessionWindow";

const vncMocks = vi.hoisted(() => ({
  native: vi.fn(() => false),
  onClose: vi.fn(),
  destroy: vi.fn(),
  endTerminal: vi.fn(),
  publish: vi.fn(),
  consumeDetachClaim: vi.fn(),
  createDetachClaim: vi.fn(),
}));

vi.mock("../../lib/vnc", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/vnc")>()),
  vncConsumeDetachClaim: vncMocks.consumeDetachClaim,
  vncCreateDetachClaim: vncMocks.createDetachClaim,
  redactVncHandoff: (params: unknown) => params,
}));

vi.mock("../../lib/i18n", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/i18n")>()),
  useT: () => (key: string) => key,
  t: (key: string) => key,
}));

vi.mock("../../lib/ipc/plugin", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/ipc/plugin")>()),
  listPlugins: async () => [],
}));

vi.mock("../../lib/appTheme", () => ({
  useAppTheme: () => ({ mode: "dark", resolvedTheme: "dark" }),
}));

vi.mock("../../lib/runtime", () => ({
  isTauriRuntime: vncMocks.native,
}));

vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ onCloseRequested: vncMocks.onClose }) }));
vi.mock("../../lib/detachWindowing", () => ({ closeCurrentDetachedWindow: vncMocks.destroy }));
vi.mock("../../lib/ipc", () => ({ closeTerminal: vncMocks.endTerminal }));
vi.mock("../../lib/detachedSession", async (original) => ({ ...await original<object>(), broadcastReattach: vncMocks.publish }));

const appState = {
  uiFontFamily: "Inter",
  uiFontSize: 13,
  addTab: vi.fn(),
  setActiveTab: vi.fn(),
  tabs: [],
};

vi.mock("../../stores/appStore", () => ({
  useAppStore: Object.assign(
    (selector: (state: typeof appState) => unknown) => selector(appState),
    { getState: () => appState },
  ),
}));

vi.mock("../../stores/aiStore", () => ({
  useAiStore: (selector: (state: { config: { fully_disabled: boolean } }) => unknown) =>
    selector({ config: { fully_disabled: true } }),
}));

const chatState = {
  drawerOpen: false,
  drawerPosition: "right",
  drawerPinned: false,
};

vi.mock("../../stores/chatStore", () => ({
  useChatStore: (selector: (state: typeof chatState) => unknown) => selector(chatState),
}));

vi.mock("../terminal/TerminalPanel", () => ({ TerminalPanel: () => null }));
vi.mock("../chat/ChatDrawer", () => ({ ChatDrawer: () => null }));
vi.mock("../tao/TaoRibbon", () => ({ TaoRibbon: () => null }));
vi.mock("../agent/CcAgentBridge", () => ({ CcAgentBridge: () => null }));
vi.mock("../../../src-tauri/plugins/vnc-client/renderer/VncPanel", () => ({
  default: ({ host, port, viewerOptions }: { host: string; port: number; viewerOptions?: unknown }) => (
    <div
      data-vnc-panel-stub
      data-host={host}
      data-port={port}
      data-viewer-options={viewerOptions ? JSON.stringify(viewerOptions) : ""}
    />
  ),
}));

const DETACHED_ID = "vnc-tab__detached";

function seedVncHandoff(): void {
  writeDetachedHandoff<DetachedVncParams>("vnc", DETACHED_ID, {
    tabId: "vnc-tab",
    sessionId: "saved-session",
    host: "",
    port: 0,
    claimId: "claim-1",
    title: "VNC fixture",
  });
}

beforeEach(() => {
  localStorage.clear();
  vncMocks.consumeDetachClaim.mockReset();
  vncMocks.createDetachClaim.mockReset();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("DetachedSessionWindow VNC handoff", () => {
  it("reuses the one-time claim request when StrictMode replays effects", async () => {
    let resolveClaim: ((claim: VncDetachClaim) => void) | undefined;
    vncMocks.consumeDetachClaim.mockImplementation(
      () => new Promise<VncDetachClaim>((resolve) => {
        resolveClaim = resolve;
      }),
    );
    seedVncHandoff();

    render(
      <StrictMode>
        <DetachedSessionWindow kind="vnc" id={DETACHED_ID} />
      </StrictMode>,
    );

    await waitFor(() => expect(vncMocks.consumeDetachClaim).toHaveBeenCalledTimes(1));
    await act(async () => {
      resolveClaim?.({
        host: "vnc.internal",
        port: 5900,
        username: "alice",
        password: "secret",
        network_settings_json: null,
        security_policy: "prefer-encryption",
        view_only: false,
        clipboard_policy: "bidirectional",
      });
    });

    await waitFor(() => {
      expect(document.querySelector("[data-vnc-panel-stub]")).toHaveAttribute(
        "data-host",
        "vnc.internal",
      );
    });
    const panel = document.querySelector("[data-vnc-panel-stub]");
    expect(panel).toHaveAttribute("data-port", "5900");
  });

  it("keeps the session's viewer options in the detached window (VNC-CONN-001)", async () => {
    const options = {
      ...DEFAULT_VNC_VIEWER_OPTIONS,
      pictureQuality: "low" as const,
      menuKey: "F9" as const,
      autoReconnect: false,
    };
    vncMocks.consumeDetachClaim.mockResolvedValue({
      host: "vnc.internal",
      port: 5900,
      username: null,
      password: null,
      network_settings_json: null,
      security_policy: "prefer-off",
      view_only: false,
      clipboard_policy: "bidirectional",
      viewer_options_json: serializeVncViewerOptions(options),
    });
    seedVncHandoff();

    render(<DetachedSessionWindow kind="vnc" id={DETACHED_ID} />);

    await waitFor(() => {
      expect(document.querySelector("[data-vnc-panel-stub]")).toHaveAttribute("data-host", "vnc.internal");
    });
    const passed = JSON.parse(document.querySelector("[data-vnc-panel-stub]")!.getAttribute("data-viewer-options")!);
    expect(passed).toEqual(options);
  });

  it("shows a handoff error instead of loading forever when claim consumption fails", async () => {
    vncMocks.consumeDetachClaim.mockRejectedValue(new Error("claim expired"));
    seedVncHandoff();

    render(<DetachedSessionWindow kind="vnc" id={DETACHED_ID} />);

    expect(await screen.findByText("fileBrowser.detachedTimedOutTitle")).toBeInTheDocument();
    expect(screen.queryByText("vnc.loading")).not.toBeInTheDocument();
  });
});


it("ends an adopted terminal on OS close without returning a tab or replaying on unload", async () => {
  vncMocks.native.mockReturnValue(true);
  vncMocks.onClose.mockResolvedValue(vi.fn());
  vncMocks.endTerminal.mockResolvedValue(undefined);
  writeDetachedHandoff("terminal", "child", { title: "shell", reattach: { terminalSessionId: "pty" } });
  try {
    render(<DetachedSessionWindow kind="terminal" id="child" />);
    const event = { preventDefault: vi.fn() };
    const close = vncMocks.onClose.mock.calls.at(-1)![0];
    await act(async () => { await Promise.all([close(event), close(event)]); });
    window.dispatchEvent(new Event("pagehide"));
    expect(event.preventDefault).toHaveBeenCalledTimes(2);
    expect(vncMocks.endTerminal).toHaveBeenCalledExactlyOnceWith("pty");
    expect(vncMocks.destroy).toHaveBeenCalledTimes(1);
    expect(vncMocks.publish).not.toHaveBeenCalled();
  } finally {
    vncMocks.native.mockReturnValue(false);
  }
});
