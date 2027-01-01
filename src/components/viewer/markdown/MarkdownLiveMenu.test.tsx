import { observeCoreLinkActions } from "../../../test/coreLinkActions";
import { useRef } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { resetWebLinkState } from "../../../lib/webLinks/openWebLink";
import { writeText } from "../../../lib/clipboard";
import { MarkdownLiveMenu } from "./MarkdownLiveMenu";

let links: ReturnType<typeof observeCoreLinkActions>;
vi.mock("../../../lib/clipboard", () => ({ writeText: vi.fn(async () => undefined) }));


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
  links = observeCoreLinkActions();
});

afterEach(() => {
  vi.restoreAllMocks();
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
  expect(internal).toHaveAttribute("aria-checked", "false");
  expect(screen.getByTestId("markdown-live-copy-selection")).toBeInTheDocument();
  fireEvent.click(internal);
  const href = "https://example.test/docs?q=1";
  await waitFor(() => expect(links.review).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    href, pluginUnavailable: true,
  })));
  expect(links.prepare).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    requestId: expect.stringMatching(/^web-link-/), source: "markdown", target: "plugin", href,
  }));
  await waitFor(() => expect(links.decide).toHaveBeenCalledExactlyOnceWith(expect.any(String), "cancel"));
  expect(links.system).not.toHaveBeenCalled();
  expect(links.direct).not.toHaveBeenCalled();

  fireEvent.contextMenu(screen.getByRole("link", { name: "Documentation" }));
  const system = await screen.findByTestId("context-menu-item-web-open-system");
  expect(system).toHaveAttribute("aria-checked", "false");
  fireEvent.click(system);
  await waitFor(() => expect(links.system).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    requestId: expect.stringMatching(/^web-link-/), source: "markdown", target: "system", href,
  })));
  expect(links.prepare).toHaveBeenCalledTimes(2);
  expect(links.prepare.mock.calls[0][0].requestId).not.toBe(links.prepare.mock.calls[1][0].requestId);
  expect(links.review).toHaveBeenCalledTimes(1);
  expect(links.direct).not.toHaveBeenCalled();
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
