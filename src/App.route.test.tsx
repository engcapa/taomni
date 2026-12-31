import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App";

const desktopImports = vi.hoisted(() => ({ evaluated: 0 }));
vi.mock("./layouts/MainLayout", () => {
  desktopImports.evaluated += 1;
  return { MainLayout: () => <div data-testid="main-layout" /> };
});
// Capture module evaluation separately from rendering, independently of test order.
const importedBeforeRouting = desktopImports.evaluated;
vi.mock("./components/filebrowser/SftpDetachedWindow", () => ({
  SftpDetachedWindow: ({ sessionId }: { sessionId: string }) => <div data-testid="sftp-detached" data-id={sessionId} />,
  detectDetachedSftpRoute: () => null,
  sweepExpiredHandoffs: () => {},
}));
vi.mock("./components/detached/DetachedSessionWindow", () => ({
  default: ({ kind, id }: { kind: string; id: string }) => (
    <div data-testid="detached-session" data-kind={kind} data-id={id} />
  ),
}));
vi.mock("./components/notes/NotesDetachedWindow", () => ({ NotesDetachedWindow: () => <div data-testid="notes-detached" /> }));
vi.mock("./components/plugins/PluginDetachedWindow", () => ({
  PluginDetachedWindow: ({ id }: { id: string }) => <div data-testid="plugin-detached" data-id={id} />,
}));
vi.mock("./components/servers/RdpServerApprovalBridge", () => ({
  RdpServerApprovalBridge: () => <div data-testid="rdp-approvals" />,
}));
vi.mock("./lib/screenshot", () => ({
  isScreenshotBoundaryWindow: () => false,
  isScreenshotOverlayWindow: () => false,
  isScreenshotPinWindow: () => false,
  isScreenshotQaFixtureWindow: () => false,
  isScreenshotRecorderWindow: () => false,
  isScreenshotScrollWindow: () => false,
}));
vi.mock("./lib/screenshotShortcut", () => ({ useScreenshotAppShortcut: () => {} }));
vi.mock("./components/screenshot/ScreenshotOverlay", () => ({ ScreenshotOverlay: () => null }));
vi.mock("./components/screenshot/PinnedImage", () => ({ PinnedImage: () => null }));
vi.mock("./components/screenshot/PinToolsWindow", () => ({ PinToolsWindow: () => null }));
vi.mock("./components/screenshot/PinBoard", () => ({ PinBoard: () => null }));
vi.mock("./components/screenshot/RecorderBar", () => ({ RecorderBar: () => null }));
vi.mock("./components/screenshot/ScrollCaptureBar", () => ({ ScrollCaptureBar: () => null }));
vi.mock("./components/screenshot/ScreenshotQaFixture", () => ({ ScreenshotQaFixture: () => null }));
vi.mock("./components/voice/VoiceSettingsDialog", () => ({ VoiceSettingsDialog: () => null }));
vi.mock("./components/ui/Tooltip", () => ({ installTooltips: () => () => {} }));
vi.mock("./hooks/useWindowAppearance", () => ({ useWindowAppearance: () => "light" }));
vi.mock("./lib/codeViewProfile", () => ({ applyCodeViewProfile: vi.fn(), loadCodeViewProfile: () => ({}) }));
vi.mock("./lib/sftpSync", () => ({ attachSftpSync: () => () => {} }));
vi.mock("./lib/nativeFileDrag", () => ({ dispatchNativeDragDrop: () => {} }));
vi.mock("./lib/webviewGuards", () => ({ useWebviewGuards: () => {} }));
vi.mock("./lib/vaultGate", () => ({
  VaultGateProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock("./components/vault/StartupVaultUnlockGate", () => ({
  StartupVaultUnlockGate: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

function setRoute(route: string) {
  window.history.replaceState(null, "", route);
  window.localStorage.clear();
}

afterEach(() => {
  cleanup();
  setRoute("/");
});

describe("App route selection", () => {
  it.each(["/#browser=abc12345", "/?browser=preview-win-1"])(
    "ignores the retired route %s without creating a detached handoff",
    async route => {
      setRoute(route);
      render(<App />);
      expect(await screen.findByTestId("main-layout")).toBeInTheDocument();
      expect(importedBeforeRouting).toBe(0);
      expect(screen.queryByTestId("browser-detached-window")).toBeNull();
      expect(screen.getByTestId("rdp-approvals")).toBeInTheDocument();
      const keys = Object.keys(window.localStorage);
      expect(keys.filter(key => key.includes("detached") || key.includes("browser"))).toEqual([]);
    },
  );

  it("falls back to the main window for an invalid browser id and keeps other detached routes intact", async () => {
    setRoute("/#browser=../escape");
    const { unmount } = render(<App />);
    expect(await screen.findByTestId("main-layout")).toBeInTheDocument();
    expect(desktopImports.evaluated).toBe(1);
    expect(screen.getByTestId("rdp-approvals")).toBeInTheDocument();
    unmount();

    setRoute("/#terminal=term-42");
    render(<App />);
    expect(await screen.findByTestId("detached-session")).toHaveAttribute("data-kind", "terminal");
    expect(screen.queryByTestId("rdp-approvals")).toBeNull();
  });
});
