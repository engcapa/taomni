import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWebLinkState } from "../../lib/browser/openWebLink";
import { NoteTextField } from "./NoteTextField";

const mocks = vi.hoisted(() => ({
  browserRequestOpen: vi.fn(),
  browserLinkTargetRead: vi.fn(),
  openExternalUrl: vi.fn(),
}));

vi.mock("../../lib/ipc/browser", async (original) => ({
  ...await original<typeof import("../../lib/ipc/browser")>(),
  browserRequestOpen: mocks.browserRequestOpen,
  browserLinkTargetRead: mocks.browserLinkTargetRead,
  listenBrowserPreferences: vi.fn(async () => () => {}),
}));
vi.mock("../../lib/sftp", async (original) => ({
  ...await original<typeof import("../../lib/sftp")>(),
  openExternalUrl: mocks.openExternalUrl,
}));

beforeEach(() => {
  resetWebLinkState();
  vi.clearAllMocks();
  mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 1 });
  mocks.browserRequestOpen.mockResolvedValue({ operationId: "op", disposition: "focused" });
  mocks.openExternalUrl.mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  resetWebLinkState();
});

function renderBody(value: string, onChange = vi.fn()) {
  render(<NoteTextField kind="body" value={value} onChange={onChange} onBlur={vi.fn()} />);
  return screen.getByTestId("note-editor-body") as HTMLTextAreaElement;
}

describe("NoteTextField web links", () => {
  it("opens the URL under the caret with Ctrl/Cmd+click through the shared dispatcher", async () => {
    const body = renderBody("Read https://example.test/docs before tomorrow.");
    body.focus();
    body.setSelectionRange(15, 15);
    fireEvent.click(body, { ctrlKey: true });
    await waitFor(() => expect(mocks.browserRequestOpen).toHaveBeenCalledWith({
      requestId: expect.stringMatching(/^web-link-/),
      source: "notepad",
      resource: { kind: "web", url: "https://example.test/docs" },
    }));
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  });

  it("leaves ordinary Ctrl+click on non-link text untouched and does not prevent typing", () => {
    const body = renderBody("No links in this sentence.");
    body.focus();
    body.setSelectionRange(3, 3);
    const event = new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true });
    body.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  });

  it("offers the shared link menu from Shift+F10 and opens the frozen URL once", async () => {
    const body = renderBody("Read https://example.test/docs before tomorrow.");
    body.focus();
    body.setSelectionRange(10, 10);
    fireEvent.keyDown(body, { key: "F10", shiftKey: true });
    const internal = await screen.findByTestId("context-menu-item-web-open-internal");
    expect(internal).toHaveAttribute("aria-checked", "true");
    expect(screen.getByTestId("context-menu-item-web-open-system")).toBeInTheDocument();
    expect(screen.getByTestId("context-menu-item-web-copy-link")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("context-menu-item-web-open-system"));
    await waitFor(() => expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://example.test/docs"));
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });

  it("does not open a menu when Shift+F10 is pressed outside any URL", () => {
    const body = renderBody("Plain text only.");
    body.focus();
    body.setSelectionRange(2, 2);
    fireEvent.keyDown(body, { key: "F10", shiftKey: true });
    expect(screen.queryByTestId("context-menu-item-web-open-internal")).not.toBeInTheDocument();
  });
});
