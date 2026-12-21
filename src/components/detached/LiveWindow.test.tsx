import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LiveWindow } from "./LiveWindow";

describe("LiveWindow", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("data-custom-theme");
    document.head.querySelectorAll("link[data-test-sheet],style[data-test-style]").forEach((node) => node.remove());
  });

  it("moves only the detach action into the owning strip when it becomes available", () => {
    const strip = document.createElement("span");
    const content = () => <input aria-label="editor" defaultValue="draft" />;
    const view = render(<LiveWindow title="test">{content}</LiveWindow>);
    const editor = screen.getByLabelText("editor");
    view.rerender(<LiveWindow title="test" detachHost={strip}>{content}</LiveWindow>);
    expect(strip.querySelector('[data-testid="live-window-detach"]')).toBeTruthy();
    expect(view.container.querySelector('[data-testid="live-window-detach"]')).toBeNull();
    expect(screen.getByLabelText("editor")).toBe(editor);
    view.rerender(<LiveWindow title="test">{content}</LiveWindow>);
    expect(strip.childElementCount).toBe(0);
    expect(screen.getByTestId("live-window-detach")).toBeVisible();
    expect(screen.getByLabelText("editor")).toBe(editor);
  });

  it("keeps the same live DOM and unsaved input when the native child closes", () => {
    const frame = document.createElement("iframe");
    document.body.appendChild(frame);
    const popup = frame.contentWindow!;
    vi.spyOn(window, "open").mockReturnValue(popup);
    const closeSpy = vi.spyOn(popup, "close").mockImplementation(() => {});
    const requestClose = vi.fn();
    render(<LiveWindow title="Draft" onChildClose={requestClose}>{() => <textarea aria-label="draft" />}</LiveWindow>);
    const draft = screen.getByLabelText("draft");
    fireEvent.change(draft, { target: { value: "unsaved" } });
    fireEvent.click(screen.getByTestId("live-window-detach"));
    expect(popup.document.querySelector("textarea")).toBe(draft);
    expect(popup.document.querySelector("button")).toBeInstanceOf(frame.contentWindow!.document.createElement("button").constructor);
    fireEvent.change(draft, { target: { value: "updated" } });
    fireEvent(popup, new Event("pagehide"));
    expect(screen.getByLabelText("draft")).toBe(draft);
    expect(draft).toHaveValue("updated");
    expect(requestClose).toHaveBeenCalledTimes(1);
    // Child closed itself: host must not call popup.close() again.
    expect(closeSpy).not.toHaveBeenCalled();
    frame.remove();
  });

  it("reports popup refusal and cleans up cleanly on mid-mount failure", () => {
    vi.spyOn(window, "open").mockReturnValueOnce(null);
    const view = render(<LiveWindow title="Doc">{() => <textarea aria-label="doc-text" />}</LiveWindow>);
    fireEvent.click(screen.getByTestId("live-window-detach"));
    expect(screen.getByRole("alert")).toBeInTheDocument();
    expect(screen.getByLabelText("doc-text")).toBeInTheDocument();

    // Simulate mid-mount exception when moving host into child body.
    const frame = document.createElement("iframe");
    document.body.appendChild(frame);
    const popup = frame.contentWindow!;
    const closeSpy = vi.spyOn(popup, "close").mockImplementation(() => {});
    vi.spyOn(popup.document.body, "appendChild").mockImplementation(() => {
      throw new Error("mount failed");
    });
    vi.spyOn(window, "open").mockReturnValueOnce(popup);
    fireEvent.click(screen.getByTestId("live-window-detach"));
    expect(screen.getByRole("alert")).toHaveTextContent("mount failed");
    expect(closeSpy).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText("doc-text")).toBeInTheDocument();
    view.unmount();
    frame.remove();
  });

  it("reattaches idempotently once and closes active child on parent pagehide", () => {
    const frame = document.createElement("iframe");
    document.body.appendChild(frame);
    const popup = frame.contentWindow!;
    vi.spyOn(window, "open").mockReturnValue(popup);
    const closeSpy = vi.spyOn(popup, "close").mockImplementation(() => {});
    render(<LiveWindow title="Work">{() => <input aria-label="field" />}</LiveWindow>);

    fireEvent.click(screen.getByTestId("live-window-detach"));
    const returnHere = screen.getByTestId("live-window-return-here");
    fireEvent.click(returnHere);
    expect(closeSpy).toHaveBeenCalledTimes(1);
    // Repeated close / pagehide after reattach does not double-close.
    fireEvent(popup, new Event("pagehide"));
    expect(closeSpy).toHaveBeenCalledTimes(1);

    // Detach again, then simulate parent page reload/pagehide cleanup.
    fireEvent.click(screen.getByTestId("live-window-detach"));
    fireEvent(window, new Event("pagehide"));
    expect(closeSpy).toHaveBeenCalledTimes(2);
    expect(screen.getByLabelText("field")).toBeInTheDocument();
    frame.remove();
  });

  it.each(["Win32", "MacIntel", "Linux"])("releases the native child on %s from either window", (platform) => {
    vi.useFakeTimers();
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
    const frame = document.createElement("iframe");
    document.body.appendChild(frame);
    const popup = frame.contentWindow!;
    vi.spyOn(window, "open").mockReturnValue(popup);
    const close = vi.spyOn(popup, "close").mockImplementation(() => {});
    render(<LiveWindow title="Draft">{() => <textarea aria-label="draft" />}</LiveWindow>);
    const draft = screen.getByLabelText("draft");
    for (const fromMain of [true, false]) {
      const detach = screen.getByTestId("live-window-detach");
      expect(detach).toHaveClass("taomni-platform-toolbar-button");
      expect(detach.querySelector("svg")).toHaveClass("w-3.5", "h-3.5");
      fireEvent.click(detach);
      const back = fromMain ? screen.getByTestId("live-window-return-here")
        : popup.document.querySelector('[data-testid="live-window-reattach"]')!;
      fireEvent.click(back);
      expect(screen.getByLabelText("draft")).toBe(draft);
      expect(popup.document.title).toBe("taomni-live-window-reattached");
      expect(close).not.toHaveBeenCalled();
      Object.defineProperty(popup, "closed", { configurable: true, value: fromMain });
      vi.advanceTimersByTime(1000);
      expect(close).toHaveBeenCalledTimes(fromMain ? 0 : 1);
      Object.defineProperty(popup, "closed", { configurable: true, value: false });
    }
    frame.remove();
  });

  it("syncs deleted theme attributes and replaces external stylesheets only after the new link loads", async () => {
    const sheet1 = document.createElement("link");
    sheet1.rel = "stylesheet";
    sheet1.href = "https://local.test/theme-a.css";
    sheet1.dataset.testSheet = "1";
    document.head.appendChild(sheet1);
    document.documentElement.setAttribute("data-custom-theme", "dark");

    const frame = document.createElement("iframe");
    document.body.appendChild(frame);
    const popup = frame.contentWindow!;
    vi.spyOn(window, "open").mockReturnValue(popup);
    vi.spyOn(popup, "close").mockImplementation(() => {});
    const view = render(<LiveWindow title="Styles">{() => <div>body</div>}</LiveWindow>);

    fireEvent.click(screen.getByTestId("live-window-detach"));
    expect(popup.document.documentElement.getAttribute("data-custom-theme")).toBe("dark");
    const firstClone = popup.document.head.querySelector('link[href="https://local.test/theme-a.css"]')!;
    expect(firstClone).not.toBeNull();

    // Remove theme attribute on parent -> must be removed on child too.
    document.documentElement.removeAttribute("data-custom-theme");
    await Promise.resolve();
    expect(popup.document.documentElement.hasAttribute("data-custom-theme")).toBe(false);

    // Replace stylesheet link -> old link remains until replacement fires load.
    const sheet2 = document.createElement("link");
    sheet2.rel = "stylesheet";
    sheet2.href = "https://local.test/theme-b.css";
    sheet2.dataset.testSheet = "2";
    sheet1.remove();
    document.head.appendChild(sheet2);
    await Promise.resolve();

    const secondClone = popup.document.head.querySelector('link[href="https://local.test/theme-b.css"]')!;
    expect(secondClone).not.toBeNull();
    expect(popup.document.head.contains(firstClone)).toBe(true);

    secondClone.dispatchEvent(new Event("load"));
    expect(popup.document.head.contains(firstClone)).toBe(false);

    view.unmount();
    frame.remove();
  });
});
