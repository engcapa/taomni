import { useRef } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { resetWebLinkState } from "../../../lib/browser/openWebLink";
import { writeText } from "../../../lib/clipboard";
import { MarkdownLiveMenu } from "./MarkdownLiveMenu";

const linkIo = vi.hoisted(() => ({
  browserRequestOpen: vi.fn(),
  browserLinkTargetRead: vi.fn(),
  openExternalUrl: vi.fn(),
}));
vi.mock("../../../lib/clipboard", () => ({ writeText: vi.fn(async () => undefined) }));
vi.mock("../../../lib/ipc/browser", async (original) => ({
  ...await original<typeof import("../../../lib/ipc/browser")>(),
  browserRequestOpen: linkIo.browserRequestOpen,
  browserLinkTargetRead: linkIo.browserLinkTargetRead,
  listenBrowserPreferences: vi.fn(async () => () => {}),
}));
vi.mock("../../../lib/sftp", async (original) => ({
  ...await original<typeof import("../../../lib/sftp")>(),
  openExternalUrl: linkIo.openExternalUrl,
}));

function Document({ enabled = true }: { enabled?: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  return <div ref={root}>
    <div className="fv-md-live-surface">
      <div className="cm-content" tabIndex={0}><p>Rendered sentence</p><p>Second paragraph</p></div>
    </div>
    <MarkdownLiveMenu root={root} enabled={enabled} onError={vi.fn()} />
  </div>;
}

beforeEach(() => {
  resetWebLinkState();
  vi.clearAllMocks();
  linkIo.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 1 });
  linkIo.browserRequestOpen.mockResolvedValue({ operationId: "op", disposition: "focused" });
  linkIo.openExternalUrl.mockResolvedValue(undefined);
});

afterEach(() => {
  window.getSelection()?.removeAllRanges();
  resetWebLinkState();
  vi.clearAllMocks();
  cleanup();
});

function LinkDocument() {
  const root = useRef<HTMLDivElement>(null);
  return <div ref={root}>
    <div className="fv-md-live-surface">
      <div className="cm-content" data-testid="link-surface" tabIndex={0}>
        <p><a href="https://example.test/docs?q=1">Documentation</a></p>
      </div>
    </div>
    <MarkdownLiveMenu root={root} enabled onError={vi.fn()} />
  </div>;
}

it("copies the selection captured at the right click and keeps copy disabled with no selection", async () => {
  render(<Document />);
  const sentence = screen.getByText("Rendered sentence");
  fireEvent.contextMenu(sentence);
  expect(screen.getByTestId("markdown-live-copy-selection")).toBeDisabled();
  fireEvent.click(screen.getByTestId("markdown-live-select-all"));
  expect(window.getSelection()?.toString()).toContain("Rendered sentence");
  fireEvent.contextMenu(sentence);
  fireEvent.click(screen.getByTestId("markdown-live-copy-selection"));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(expect.stringContaining("Second paragraph")));
  expect(screen.queryByTestId("markdown-live-context-menu")).toBeNull();
});

it("removes the browse menu when editing takes ownership", () => {
  const { rerender } = render(<Document />);
  fireEvent.contextMenu(screen.getByText("Rendered sentence"));
  expect(screen.getByTestId("markdown-live-context-menu")).toBeVisible();
  rerender(<Document enabled={false} />);
  fireEvent.contextMenu(screen.getByText("Rendered sentence"));
  expect(screen.queryByTestId("markdown-live-context-menu")).toBeNull();
});

it("offers the shared link menu for rendered anchors and dispatches the frozen link once", async () => {
  render(<LinkDocument />);
  fireEvent.contextMenu(screen.getByRole("link", { name: "Documentation" }));
  const internal = await screen.findByTestId("context-menu-item-web-open-internal");
  expect(internal).toHaveAttribute("aria-checked", "true");
  expect(screen.getByTestId("markdown-live-copy-selection")).toBeInTheDocument();
  fireEvent.click(internal);
  await waitFor(() => expect(linkIo.browserRequestOpen).toHaveBeenCalledWith({
    requestId: expect.stringMatching(/^web-link-/),
    source: "markdown",
    resource: { kind: "web", url: "https://example.test/docs?q=1" },
  }));
  expect(linkIo.openExternalUrl).not.toHaveBeenCalled();

  // Re-open the menu for the same anchor and pick the one-time system target.
  fireEvent.contextMenu(screen.getByRole("link", { name: "Documentation" }));
  fireEvent.click(await screen.findByTestId("context-menu-item-web-open-system"));
  await waitFor(() => expect(linkIo.openExternalUrl).toHaveBeenCalledWith("https://example.test/docs?q=1"));
});

it("opens the link menu from Shift+F10 when the caret/selection is inside an anchor", async () => {
  render(<LinkDocument />);
  const link = screen.getByRole("link", { name: "Documentation" });
  const range = document.createRange();
  range.selectNodeContents(link);
  const selection = window.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  fireEvent.keyDown(screen.getByTestId("link-surface"), { key: "F10", shiftKey: true });
  expect(await screen.findByTestId("context-menu-item-web-open-internal")).toBeInTheDocument();
});
