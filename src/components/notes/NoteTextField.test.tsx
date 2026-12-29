import { observeCoreLinkActions } from "../../test/coreLinkActions";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWebLinkState } from "../../lib/webLinks/openWebLink";
import { NoteTextField } from "./NoteTextField";

let links: ReturnType<typeof observeCoreLinkActions>;


beforeEach(() => {
  resetWebLinkState();
  vi.clearAllMocks();
  links = observeCoreLinkActions();
});

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  resetWebLinkState();
});

function renderBody(value: string, onChange = vi.fn()) {
  render(<NoteTextField kind="body" value={value} onChange={onChange} onBlur={vi.fn()} />);
  return screen.getByTestId("note-editor-body") as HTMLTextAreaElement;
}

describe("NoteTextField web links", () => {
  it("reviews the exact URL under the caret on Ctrl/Cmd+click and honours cancellation", async () => {
    const body = renderBody("Read https://example.test/docs before tomorrow.");
    body.focus();
    body.setSelectionRange(15, 15);
    fireEvent.click(body, { ctrlKey: true });
    await waitFor(() => expect(links.review).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      href: "https://example.test/docs", pluginUnavailable: false,
    })));
    expect(links.prepare).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      requestId: expect.stringMatching(/^web-link-/), source: "notepad",
      href: "https://example.test/docs", target: "default",
    }));
    await waitFor(() => expect(links.decide).toHaveBeenCalledExactlyOnceWith(expect.any(String), "cancel"));
    expect(links.system).not.toHaveBeenCalled();
    expect(links.direct).not.toHaveBeenCalled();
  });

  it("leaves ordinary Ctrl+click on non-link text untouched and does not prevent typing", () => {
    const body = renderBody("No links in this sentence.");
    body.focus();
    body.setSelectionRange(3, 3);
    const event = new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true });
    body.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(links.prepare).not.toHaveBeenCalled();
    expect(links.direct).not.toHaveBeenCalled();
  });

  it("offers the shared link menu from Shift+F10 and opens the frozen URL once", async () => {
    const body = renderBody("Read https://example.test/docs before tomorrow.");
    body.focus();
    body.setSelectionRange(10, 10);
    fireEvent.keyDown(body, { key: "F10", shiftKey: true });
    const internal = await screen.findByTestId("context-menu-item-web-open-internal");
    expect(internal).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("context-menu-item-web-open-system")).toBeInTheDocument();
    expect(screen.getByTestId("context-menu-item-web-copy-link")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("context-menu-item-web-open-system"));
    await waitFor(() => expect(links.system).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      requestId: expect.stringMatching(/^web-link-/), source: "notepad",
      href: "https://example.test/docs", target: "system",
    })));
    expect(links.prepare).toHaveBeenCalledOnce();
    expect(links.review).not.toHaveBeenCalled();
    expect(links.direct).not.toHaveBeenCalled();
  });

  it("does not open a menu when Shift+F10 is pressed outside any URL", () => {
    const body = renderBody("Plain text only.");
    body.focus();
    body.setSelectionRange(2, 2);
    fireEvent.keyDown(body, { key: "F10", shiftKey: true });
    expect(screen.queryByTestId("context-menu-item-web-open-internal")).not.toBeInTheDocument();
  });
});
