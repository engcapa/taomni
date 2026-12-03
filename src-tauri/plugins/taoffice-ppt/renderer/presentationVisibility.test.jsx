import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import * as React from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { openPresentation } from "./presentationPackage.js";
import { slideHiddenKey } from "./presentationVisibility.js";

const sample = new Uint8Array(readFileSync(resolve("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx")));
let PresentationViewer;
let draftPresentation;

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    i18n: { useLocale: () => ({ locale: "en-US" }) },
    ui: {
      AnchoredMenu: ({ items, testId, onClose }) => <div role="menu" data-testid={testId}>
        {items.map((item) => <button key={item.testId} type="button" role="menuitemcheckbox"
          aria-checked={item.checked} disabled={item.disabled} data-testid={item.testId}
          onClick={() => { item.onClick(); onClose("select"); }}>{item.label}</button>)}
      </div>,
    },
  });
}

beforeAll(async () => {
  stubHost();
  ({ default: PresentationViewer } = await import("./PresentationViewer.jsx"));
  ({ draftPresentation } = await import("./useSlideStructure.js"));
  vi.unstubAllGlobals();
});

beforeEach(() => {
  stubHost();
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("IntersectionObserver", class { observe() {} disconnect() {} });
  HTMLElement.prototype.scrollIntoView = vi.fn();
});

afterEach(() => {
  cleanup();
  delete HTMLElement.prototype.scrollIntoView;
  vi.unstubAllGlobals();
});

function createSource(initial) {
  let stored = initial;
  const saves = [];
  return {
    get stored() { return stored; },
    saves,
    document: {
      name: "ppt-review.pptx",
      extension: "pptx",
      platform: "linux",
      read: async () => new Blob([stored]),
      saveCopy: async (bytes) => { stored = bytes; return "/tmp/ppt-review-copy.pptx"; },
      saveOriginal: async ({ requestId, revision, bytes }) => {
        stored = bytes;
        saves.push(bytes);
        return { requestId, revision };
      },
    },
  };
}

function statusDirty() {
  return screen.getByTestId("taoffice-ppt-ribbon").querySelector('[role="status"]').getAttribute("data-dirty");
}

it("keeps baseline slide visibility intact in draftPresentation", () => {
  const base = openPresentation(sample);
  const edits = new Map([[slideHiddenKey(base.slides[0].path), true]]);
  expect(draftPresentation(base, edits)).toBe(base);
  expect(draftPresentation(base, edits).slides[0].hidden).toBe(false);
});

it("restores clean dirty state on hide -> unhide, supports undo/redo, and round-trips save and reopen", async () => {
  const host = createSource(sample);
  const { unmount } = render(<PresentationViewer document={host.document} active />);
  await waitFor(() => expect(screen.getAllByTestId("taoffice-ppt-thumbnail")).toHaveLength(2));

  expect(statusDirty()).toBe("false");
  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-tab-show"));
  const hideButton = screen.getByTestId("taoffice-ppt-hide-slide");
  expect(hideButton).toHaveAttribute("aria-pressed", "false");

  // Clean file: Hide -> dirty, Unhide -> clean again.
  fireEvent.click(hideButton);
  expect(statusDirty()).toBe("true");
  expect(hideButton).toHaveAttribute("aria-pressed", "true");
  expect(screen.getAllByTestId("taoffice-ppt-thumbnail")[0]).toHaveAttribute("aria-label", expect.stringMatching(/Hidden/));

  fireEvent.click(hideButton);
  expect(statusDirty()).toBe("false");
  expect(hideButton).toHaveAttribute("aria-pressed", "false");
  expect(screen.getAllByTestId("taoffice-ppt-thumbnail")[0]).not.toHaveAttribute("aria-label", expect.stringMatching(/Hidden/));

  // Undo restores hidden + dirty; redo returns to clean.
  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-undo"));
  expect(statusDirty()).toBe("true");
  expect(hideButton).toHaveAttribute("aria-pressed", "true");

  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-redo"));
  expect(statusDirty()).toBe("false");
  expect(hideButton).toHaveAttribute("aria-pressed", "false");

  // Undo back to hidden, verify Slide Show skips hidden slide 1, then save.
  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-undo"));
  expect(hideButton).toHaveAttribute("aria-pressed", "true");
  fireEvent.click(screen.getByTestId("taoffice-ppt-show-first"));
  expect(screen.getByTestId("taoffice-ppt-show-scene")).toHaveAttribute("data-slide", "2");
  fireEvent.click(screen.getByTestId("taoffice-ppt-show-close"));

  fireEvent.click(screen.getByTestId("taoffice-document-save"));
  await waitFor(() => expect(statusDirty()).toBe("false"));
  expect(host.saves).toHaveLength(1);
  expect(openPresentation(host.stored).slides.map((slide) => slide.hidden)).toEqual([true, false]);

  // Unhide without reopening, save again, and verify show="0" is cleared on disk.
  fireEvent.click(hideButton);
  expect(statusDirty()).toBe("true");
  expect(hideButton).toHaveAttribute("aria-pressed", "false");
  fireEvent.click(screen.getByTestId("taoffice-document-save"));
  await waitFor(() => expect(statusDirty()).toBe("false"));
  expect(host.saves).toHaveLength(2);
  expect(openPresentation(host.stored).slides.map((slide) => slide.hidden)).toEqual([false, false]);

  // Re-hide and save, then reopen as a fresh hidden document and test Unhide -> Hide dirty reset.
  fireEvent.click(hideButton);
  fireEvent.click(screen.getByTestId("taoffice-document-save"));
  await waitFor(() => expect(statusDirty()).toBe("false"));
  unmount();

  const reopened = createSource(host.stored);
  render(<PresentationViewer document={reopened.document} active />);
  await waitFor(() => expect(screen.getAllByTestId("taoffice-ppt-thumbnail")).toHaveLength(2));
  expect(statusDirty()).toBe("false");
  expect(screen.getAllByTestId("taoffice-ppt-thumbnail")[0]).toHaveAttribute("aria-label", expect.stringMatching(/Hidden/));

  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-tab-show"));
  const reopenedHide = screen.getByTestId("taoffice-ppt-hide-slide");
  expect(reopenedHide).toHaveAttribute("aria-pressed", "true");

  fireEvent.click(reopenedHide);
  expect(statusDirty()).toBe("true");
  expect(reopenedHide).toHaveAttribute("aria-pressed", "false");

  fireEvent.click(reopenedHide);
  expect(statusDirty()).toBe("false");
  expect(reopenedHide).toHaveAttribute("aria-pressed", "true");

  // Undo back to unhidden, verify From Current on slide 2 works, then save unhidden file.
  fireEvent.click(screen.getByTestId("taoffice-ppt-ribbon-undo"));
  expect(statusDirty()).toBe("true");
  expect(reopenedHide).toHaveAttribute("aria-pressed", "false");
  fireEvent.click(screen.getAllByTestId("taoffice-ppt-thumbnail")[1]);
  fireEvent.click(screen.getByTestId("taoffice-ppt-show-current"));
  expect(screen.getByTestId("taoffice-ppt-show-scene")).toHaveAttribute("data-slide", "2");
  fireEvent.click(screen.getByTestId("taoffice-ppt-show-close"));

  await act(async () => { fireEvent.click(screen.getByTestId("taoffice-document-save")); });
  await waitFor(() => expect(statusDirty()).toBe("false"));
  const finalDeck = openPresentation(reopened.stored);
  expect(finalDeck.slides.map((slide) => slide.hidden)).toEqual([false, false]);
  expect(finalDeck.slides[0].xml).not.toMatch(/show="0"/u);
});
