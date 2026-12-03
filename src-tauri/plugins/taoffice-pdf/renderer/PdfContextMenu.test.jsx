import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { changePageLayout, originalPages } from "./pdfEditorState.js";

let PdfContextMenu;

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    ui: {
      AnchoredMenu: ({ items, testId, ariaLabel, onClose }) => <div role="menu" aria-label={ariaLabel}
        data-testid={testId} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") onClose("escape"); }}>
        {items.filter((item) => !item.separator).map((item) => <button key={item.testId} type="button"
          role={item.role ?? (item.checked !== undefined ? "menuitemcheckbox" : "menuitem")}
          aria-checked={item.checked} disabled={item.disabled} data-testid={item.testId}
          onClick={() => { item.onClick(); onClose("action"); }}>{item.label}</button>)}
      </div>,
    },
  });
}

beforeAll(async () => {
  stubHost();
  ({ PdfContextMenu } = await import("./PdfContextMenu.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(stubHost);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("rotates pages counter-clockwise in changePageLayout", () => {
  const initial = originalPages(2);
  const ccw = changePageLayout(initial, 1, "rotate-ccw");
  expect(ccw[0].rotation).toBe(270);
  const back = changePageLayout(ccw, 1, "rotate");
  expect(back[0].rotation).toBe(0);
});

it("renders text selection, page surface, and thumbnail context menus and respects permissions", () => {
  const trigger = document.createElement("div");
  trigger.tabIndex = 0;
  document.body.append(trigger);
  const commands = {
    saving: false,
    canAnnotate: true,
    canAssemble: true,
    pageCount: 2,
    readingTool: "select",
    fitWidth: true,
    navOpen: true,
    copy: vi.fn(),
    mark: vi.fn(),
    rotateView: vi.fn(),
    selectReadingTool: vi.fn(),
    setFitWidth: vi.fn(),
    openSearch: vi.fn(),
    toggleNav: vi.fn(),
    pageAction: vi.fn(),
  };

  // Text selection menu: Copy, Highlight, Underline, Strikethrough, and Escape focus return.
  const close = vi.fn();
  const { rerender } = render(<PdfContextMenu request={{ kind: "text", text: "Regional report", trigger, point: { x: 40, y: 40 } }}
    close={close} commands={commands} label={(_, en) => en} platform="linux" />);
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-copy"));
  expect(commands.copy).toHaveBeenCalledWith("Regional report");
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-highlight"));
  expect(commands.mark).toHaveBeenCalledWith("highlight");
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-underline"));
  expect(commands.mark).toHaveBeenCalledWith("underline");
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-strikeout"));
  expect(commands.mark).toHaveBeenCalledWith("strikeout");
  fireEvent.keyDown(screen.getByTestId("taoffice-pdf-context-menu"), { key: "Escape" });
  expect(document.activeElement).toBe(trigger);

  // Page surface menu: rotate right/left, reading tools, fit width, find, toggle nav.
  rerender(<PdfContextMenu request={{ kind: "page", trigger, point: { x: 80, y: 80 } }}
    close={close} commands={commands} label={(_, en) => en} platform="linux" />);
  expect(screen.getByTestId("taoffice-pdf-context-select-tool")).toHaveAttribute("aria-checked", "true");
  expect(screen.getByTestId("taoffice-pdf-context-hand-tool")).toHaveAttribute("aria-checked", "false");
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-rotate-right"));
  expect(commands.rotateView).toHaveBeenCalledWith(90);
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-rotate-left"));
  expect(commands.rotateView).toHaveBeenCalledWith(270);
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-hand-tool"));
  expect(commands.selectReadingTool).toHaveBeenCalledWith("hand");
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-find"));
  expect(commands.openSearch).toHaveBeenCalledWith(trigger);
  fireEvent.click(screen.getByTestId("taoffice-pdf-context-toggle-nav"));
  expect(commands.toggleNav).toHaveBeenCalledWith(trigger);

  // Thumbnail menu: boundary disables move earlier on page 1, invokes rotate-ccw / move later / delete.
  rerender(<PdfContextMenu request={{ kind: "thumbnail", position: 1, sourceNumber: 1, trigger, point: { x: 20, y: 40 } }}
    close={close} commands={commands} label={(_, en) => en} platform="linux" />);
  expect(screen.getByTestId("taoffice-pdf-thumb-move-earlier")).toBeDisabled();
  expect(screen.getByTestId("taoffice-pdf-thumb-move-later")).not.toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-pdf-thumb-rotate-left"));
  expect(commands.pageAction).toHaveBeenCalledWith(1, "rotate-ccw");
  fireEvent.click(screen.getByTestId("taoffice-pdf-thumb-delete"));
  expect(commands.pageAction).toHaveBeenCalledWith(1, "remove");

  // Restricted permissions disable markup & page assembly commands.
  rerender(<PdfContextMenu request={{ kind: "thumbnail", position: 1, sourceNumber: 1, trigger, point: { x: 20, y: 40 } }}
    close={close} commands={{ ...commands, canAssemble: false }} label={(_, en) => en} platform="linux" />);
  expect(screen.getByTestId("taoffice-pdf-thumb-rotate-right")).toBeDisabled();
  expect(screen.getByTestId("taoffice-pdf-thumb-delete")).toBeDisabled();
  trigger.remove();
});
